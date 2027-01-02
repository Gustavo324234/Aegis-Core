import React, { useEffect, useState } from 'react';
import { Activity, Copy, Check, Download, ExternalLink, KeyRound, Loader2, LogIn, Plus, Power, RefreshCw, Terminal, Trash2 } from 'lucide-react';
import { isSafeHttpUrl } from '../../utils/safeUrl';
import { useTranslation } from '../../i18n';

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
    install_package?: string | null;
    installed: boolean;
    enabled: boolean;
    tasks: string[];
}

interface RouterInspectorSnapshot {
    keys: KeyInspectorEntry[];
    cli_harnesses: CliHarnessStatus[];
    can_manage_cli_harnesses?: boolean;
    cli_installer_available?: boolean;
    stats: {
        open_provider_circuits: Record<string, number>;
        open_model_circuits: Record<string, number>;
        observed_latency_ms?: Record<string, number>;
        resilience?: {
            rate_limits_absorbed: number;
            failures_absorbed: number;
            failover_rotations: number;
            free_turns_completed: number;
            paid_turns_completed: number;
            free_share_pct?: number | null;
            user_thumbs_up?: number;
            user_thumbs_down?: number;
        };
    };
}

interface SystemThroughputStatus {
    tokens_per_second?: number;
    total_tokens_session?: number;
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

interface CliHarnessLoginResult {
    id: string;
    binary: string;
    auth_url?: string | null;
    device_code?: string | null;
    message: string;
    output: string;
}

interface VirtualKeyItem {
    key_id: string;
    label: string;
    scope: string;
    created_at: string;
    revoked: boolean;
}

export const RouterInspector: React.FC<RouterInspectorProps> = ({ tenantId, sessionKey }) => {
    const { lang } = useTranslation();
    const isEn = lang === 'en';
    const [data, setData] = useState<RouterInspectorSnapshot | null>(null);
    const [throughput, setThroughput] = useState<SystemThroughputStatus | null>(null);
    const [copiedSnippet, setCopiedSnippet] = useState<'curl' | 'python' | 'node' | null>(null);
    const [virtualKeys, setVirtualKeys] = useState<VirtualKeyItem[]>([]);
    const [newKeyLabel, setNewKeyLabel] = useState('');
    const [createdRawKey, setCreatedRawKey] = useState<string | null>(null);
    const [copiedRawKey, setCopiedRawKey] = useState(false);
    const [creatingKey, setCreatingKey] = useState(false);
    const [loading, setLoading] = useState(false);
    const [showAccounts, setShowAccounts] = useState(false);
    const [installingId, setInstallingId] = useState<string | null>(null);
    const [installingAll, setInstallingAll] = useState(false);
    const [loggingInId, setLoggingInId] = useState<string | null>(null);
    const [togglingId, setTogglingId] = useState<string | null>(null);
    const [loginResult, setLoginResult] = useState<CliHarnessLoginResult | null>(null);
    const [installMessage, setInstallMessage] = useState<{ type: 'ok' | 'err'; text: string } | null>(null);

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
            const vkRes = await fetch('/api/router/v3/virtual-keys', {
                headers: {
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
            });
            if (vkRes.ok) {
                const vkJson = (await vkRes.json()) as { keys?: VirtualKeyItem[] };
                setVirtualKeys(Array.isArray(vkJson.keys) ? vkJson.keys : []);
            }
            const statusRes = await fetch('/api/status', {
                headers: {
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
            });
            if (statusRes.ok) {
                setThroughput((await statusRes.json()) as SystemThroughputStatus);
            }
        } catch {
            // Keep last snapshot when backend is temporarily unreachable.
        } finally {
            setLoading(false);
        }
    };

    const createVirtualKey = async () => {
        if (!tenantId || !sessionKey || creatingKey) return;
        setCreatingKey(true);
        try {
            const res = await fetch('/api/router/v3/virtual-keys', {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
                body: JSON.stringify({ label: newKeyLabel.trim() || 'API Client' }),
            });
            if (res.ok) {
                const created = (await res.json()) as { raw_key?: string };
                if (created.raw_key) {
                    setCreatedRawKey(created.raw_key);
                    setCopiedRawKey(false);
                }
                setNewKeyLabel('');
                await load();
            }
        } finally {
            setCreatingKey(false);
        }
    };

    const revokeVirtualKey = async (keyId: string) => {
        if (!tenantId || !sessionKey) return;
        await fetch(`/api/router/v3/virtual-keys/${encodeURIComponent(keyId)}`, {
            method: 'DELETE',
            headers: {
                'x-citadel-tenant': tenantId,
                'x-citadel-key': sessionKey,
            },
        });
        await load();
    };

    const installOne = async (harness: CliHarnessStatus): Promise<boolean> => {
        if (!tenantId || !sessionKey) return false;
        setInstallingId(harness.id);
        setInstallMessage(null);
        try {
            const res = await fetch(`/api/router/v3/harnesses/${encodeURIComponent(harness.id)}/install`, {
                method: 'POST',
                headers: {
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
            });
            if (!res.ok) {
                let errText = `Error HTTP ${res.status}`;
                try {
                    const errBody = (await res.json()) as { error?: string; message?: string };
                    errText = errBody.error || errBody.message || errText;
                } catch {
                    const txt = await res.text().catch(() => '');
                    if (txt.trim()) errText = txt.trim().slice(0, 240);
                }
                setInstallMessage({ type: 'err', text: `No se pudo instalar ${harness.binary}: ${errText}` });
                return false;
            }
            const result = (await res.json()) as { installed?: boolean; binary?: string };
            if (result.installed === false) {
                setInstallMessage({
                    type: 'err',
                    text: `${harness.binary} se instaló pero aún no aparece en PATH. Reiniciá Aegis o la terminal.`,
                });
            } else {
                setInstallMessage({
                    type: 'ok',
                    text: `${harness.binary} instalado correctamente. Si requiere login, ejecutá '${harness.binary}' una vez en tu terminal.`,
                });
            }
            await load();
            return true;
        } catch {
            setInstallMessage({
                type: 'err',
                text: `Error de red al instalar ${harness.binary}.`,
            });
            return false;
        } finally {
            setInstallingId(null);
        }
    };

    const toggleHarness = async (harness: CliHarnessStatus) => {
        if (!tenantId || !sessionKey || togglingId) return;
        setTogglingId(harness.id);
        setInstallMessage(null);
        try {
            const res = await fetch(`/api/router/v3/harnesses/${encodeURIComponent(harness.id)}/toggle`, {
                method: 'PUT',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
                body: JSON.stringify({ enabled: !harness.enabled }),
            });
            if (!res.ok) {
                setInstallMessage({ type: 'err', text: `No se pudo cambiar el estado de ${harness.binary}.` });
                return;
            }
            await load();
        } catch {
            setInstallMessage({ type: 'err', text: `Error de red al cambiar ${harness.binary}.` });
        } finally {
            setTogglingId(null);
        }
    };

    const connectHarness = async (harness: CliHarnessStatus) => {
        if (!tenantId || !sessionKey || loggingInId) return;
        setLoggingInId(harness.id);
        setLoginResult(null);
        setInstallMessage(null);
        try {
            const res = await fetch(`/api/router/v3/harnesses/${encodeURIComponent(harness.id)}/login`, {
                method: 'POST',
                headers: {
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
            });
            if (!res.ok) {
                let errText = `Error HTTP ${res.status}`;
                try {
                    const errBody = (await res.json()) as { error?: string; message?: string };
                    errText = errBody.error || errBody.message || errText;
                } catch {
                    // ignore non-json error body
                }
                setInstallMessage({ type: 'err', text: `No se pudo iniciar sesión en ${harness.binary}: ${errText}` });
                return;
            }
            const result = (await res.json()) as CliHarnessLoginResult;
            setLoginResult(result);
        } catch {
            setInstallMessage({ type: 'err', text: `Error de red al conectar ${harness.binary}.` });
        } finally {
            setLoggingInId(null);
        }
    };

    const installMissing = async () => {
        if (!data || installingAll || installingId) return;
        const missing = data.cli_harnesses.filter((h) => !h.installed);
        if (missing.length === 0) return;
        setInstallingAll(true);
        let okCount = 0;
        const failed: string[] = [];
        try {
            for (const h of missing) {
                const ok = await installOne(h);
                if (ok) okCount += 1;
                else failed.push(h.binary);
            }
            if (failed.length === 0) {
                setInstallMessage({
                    type: 'ok',
                    text: `Se instalaron ${okCount} CLI harness${okCount === 1 ? '' : 'es'} faltante${okCount === 1 ? '' : 's'}. Si alguno requiere login, ejecutalo una vez en tu terminal.`,
                });
            } else {
                setInstallMessage({
                    type: 'err',
                    text: `Instalados: ${okCount}. Fallaron: ${failed.join(', ')}.`,
                });
            }
        } finally {
            setInstallingAll(false);
            setInstallingId(null);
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
                    {data.stats.resilience && (
                        <div className="space-y-2">
                            <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
                                <div className="px-2.5 py-2 rounded-lg bg-black/30 border border-white/5 font-mono">
                                    <p className="text-[9px] uppercase tracking-wider text-white/40">429 absorbidos</p>
                                    <p className="text-sm font-semibold text-amber-300">
                                        {data.stats.resilience.rate_limits_absorbed}
                                    </p>
                                </div>
                                <div className="px-2.5 py-2 rounded-lg bg-black/30 border border-white/5 font-mono">
                                    <p className="text-[9px] uppercase tracking-wider text-white/40">Rotaciones</p>
                                    <p className="text-sm font-semibold text-aegis-cyan">
                                        {data.stats.resilience.failover_rotations}
                                    </p>
                                </div>
                                <div className="px-2.5 py-2 rounded-lg bg-black/30 border border-white/5 font-mono">
                                    <p className="text-[9px] uppercase tracking-wider text-white/40">Fallos absorbidos</p>
                                    <p className="text-sm font-semibold text-rose-300">
                                        {data.stats.resilience.failures_absorbed}
                                    </p>
                                </div>
                                <div className="px-2.5 py-2 rounded-lg bg-black/30 border border-white/5 font-mono">
                                    <p className="text-[9px] uppercase tracking-wider text-white/40">Gratis / Local</p>
                                    <p className="text-sm font-semibold text-emerald-300">
                                        {typeof data.stats.resilience.free_share_pct === 'number'
                                            ? `${data.stats.resilience.free_share_pct.toFixed(1)}%`
                                            : '—'}
                                    </p>
                                </div>
                            </div>
                            {(() => {
                                const latVals = Object.values(data.stats.observed_latency_ms ?? {}).filter((v) => v > 0);
                                const avgLat =
                                    latVals.length > 0
                                        ? Math.round(latVals.reduce((a, b) => a + b, 0) / latVals.length)
                                        : null;
                                const up = data.stats.resilience?.user_thumbs_up ?? 0;
                                const down = data.stats.resilience?.user_thumbs_down ?? 0;
                                const tps = throughput?.tokens_per_second ?? 0;
                                return (
                                    <div className="flex flex-wrap items-center gap-3 px-2.5 py-1.5 rounded-lg bg-black/25 border border-white/5 text-[10px] font-mono text-white/60">
                                        <span>
                                            Turnos $0: <span className="text-emerald-300">{data.stats.resilience?.free_turns_completed ?? 0}</span>
                                        </span>
                                        {avgLat !== null && (
                                            <span>
                                                Latencia EWMA: <span className="text-aegis-cyan">{avgLat} ms</span>
                                            </span>
                                        )}
                                        {tps > 0 && (
                                            <span>
                                                Velocidad: <span className="text-aegis-cyan">{tps.toFixed(1)} tok/s</span>
                                            </span>
                                        )}
                                        {(up > 0 || down > 0) && (
                                            <span>
                                                Feedback: <span className="text-emerald-300">👍 {up}</span>{' '}
                                                <span className="text-amber-300">👎 {down}</span>
                                            </span>
                                        )}
                                    </div>
                                );
                            })()}
                        </div>
                    )}
                    <div className="space-y-1.5">
                        <div className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-lg bg-black/30 border border-white/5 text-[11px] font-mono">
                            <span className="text-white/75">
                                {data.keys.length} cuenta{data.keys.length === 1 ? '' : 's'} ·{' '}
                                <span className="text-emerald-300">
                                    {data.keys.filter((k) => k.healthy).length} saludable
                                    {data.keys.filter((k) => k.healthy).length === 1 ? '' : 's'}
                                </span>
                                {data.keys.some((k) => !k.healthy) && (
                                    <>
                                        {' · '}
                                        <span className="text-rose-300">
                                            {data.keys.filter((k) => !k.healthy).length} en cooldown
                                        </span>
                                    </>
                                )}
                            </span>
                            {data.keys.length > 0 && (
                                <button
                                    type="button"
                                    onClick={() => setShowAccounts((prev) => !prev)}
                                    className="text-[10px] text-aegis-cyan hover:text-white transition"
                                >
                                    {showAccounts ? 'Ocultar' : 'Ver detalle'}
                                </button>
                            )}
                        </div>
                        {showAccounts && data.keys.length > 0 && (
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

                    {(() => {
                        const canManage = Boolean(data.can_manage_cli_harnesses);
                        const canInstall = canManage && Boolean(data.cli_installer_available);
                        const visibleHarnesses = canInstall
                            ? data.cli_harnesses
                            : data.cli_harnesses.filter((h) => h.installed);

                        if (!canManage && visibleHarnesses.length === 0) {
                            return null;
                        }

                        return (
                            <div className="space-y-1.5">
                                <div className="flex items-center justify-between gap-2">
                                    <p className="text-[10px] font-mono uppercase tracking-wider text-white/40 flex items-center gap-1.5">
                                        <Terminal className="w-3 h-3" /> CLI Harnesses detectados (opt-in)
                                    </p>
                                    {canInstall && data.cli_harnesses.some((h) => !h.installed) && (
                                        <button
                                            type="button"
                                            onClick={() => void installMissing()}
                                            disabled={installingAll || installingId !== null}
                                            className="inline-flex items-center gap-1.5 px-2 py-0.5 rounded border border-aegis-cyan/40 bg-aegis-cyan/10 text-aegis-cyan hover:bg-aegis-cyan/20 text-[10px] font-mono transition disabled:opacity-40"
                                            title="Instalar globalmente los CLI harnesses faltantes con npm"
                                        >
                                            {installingAll ? (
                                                <Loader2 className="w-3 h-3 animate-spin" />
                                            ) : (
                                                <Download className="w-3 h-3" />
                                            )}
                                            {installingAll ? 'Instalando...' : 'Instalar faltantes'}
                                        </button>
                                    )}
                                </div>
                                {visibleHarnesses.length === 0 ? (
                                    <p className="text-[10px] font-mono text-white/40 px-2.5 py-1.5 rounded-lg bg-black/25 border border-white/5">
                                        Sin CLI locales detectados en el host (opcional: requiere Node.js/npm en el servidor).
                                    </p>
                                ) : (
                                    <div className="flex flex-wrap gap-1.5">
                                        {visibleHarnesses.map((h) => {
                                            if (h.installed) {
                                                const toggling = togglingId === h.id;
                                                const loggingIn = loggingInId === h.id;
                                                return (
                                                    <div
                                                        key={h.id}
                                                        className={`inline-flex items-center gap-1 px-2 py-1 rounded-lg border text-[10px] font-mono ${
                                                            h.enabled
                                                                ? 'bg-emerald-500/10 text-emerald-300 border-emerald-500/35'
                                                                : 'bg-white/5 text-white/75 border-white/15'
                                                        }`}
                                                    >
                                                        <span>{h.binary}</span>
                                                        {canManage ? (
                                                            <>
                                                                <button
                                                                    type="button"
                                                                    onClick={() => void toggleHarness(h)}
                                                                    disabled={toggling || loggingIn}
                                                                    className={`inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded border text-[9px] transition disabled:opacity-40 ${
                                                                        h.enabled
                                                                            ? 'bg-emerald-500/20 border-emerald-400/40 text-emerald-200 hover:bg-emerald-500/30'
                                                                            : 'bg-white/5 border-white/15 text-aegis-cyan hover:bg-aegis-cyan/15 hover:border-aegis-cyan/40'
                                                                    }`}
                                                                    title={
                                                                        h.enabled
                                                                            ? `Desactivar ${h.binary} para subagentes`
                                                                            : `Activar ${h.binary} para ejecutar subagentes`
                                                                    }
                                                                >
                                                                    {toggling ? (
                                                                        <Loader2 className="w-2.5 h-2.5 animate-spin" />
                                                                    ) : (
                                                                        <Power className="w-2.5 h-2.5" />
                                                                    )}
                                                                    {h.enabled ? 'Activo' : 'Activar'}
                                                                </button>
                                                                <button
                                                                    type="button"
                                                                    onClick={() => void connectHarness(h)}
                                                                    disabled={loggingIn || toggling}
                                                                    className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded border border-white/15 bg-black/30 text-white/75 hover:text-white hover:border-aegis-cyan/40 text-[9px] transition disabled:opacity-40"
                                                                    title={`Conectar cuenta de ${h.display_name}`}
                                                                >
                                                                    {loggingIn ? (
                                                                        <Loader2 className="w-2.5 h-2.5 animate-spin" />
                                                                    ) : (
                                                                        <LogIn className="w-2.5 h-2.5" />
                                                                    )}
                                                                    Conectar cuenta
                                                                </button>
                                                            </>
                                                        ) : (
                                                            <span className="text-[9px] text-emerald-200/80">
                                                                {h.enabled ? 'Activo' : 'Disponible'}
                                                            </span>
                                                        )}
                                                    </div>
                                                );
                                            }
                                            if (!canInstall) return null;
                                            const busy = installingId === h.id;
                                            return (
                                                <button
                                                    key={h.id}
                                                    type="button"
                                                    onClick={() => void installOne(h)}
                                                    disabled={installingAll || installingId !== null}
                                                    className="inline-flex items-center gap-1 px-2 py-0.5 rounded border text-[10px] font-mono bg-white/5 text-white/60 border-white/15 hover:text-aegis-cyan hover:border-aegis-cyan/40 hover:bg-aegis-cyan/10 transition disabled:opacity-40"
                                                    title={
                                                        h.install_package
                                                            ? `Instalar ${h.install_package} (npm install -g)`
                                                            : `Instalar ${h.binary}`
                                                    }
                                                >
                                                    {busy ? (
                                                        <Loader2 className="w-2.5 h-2.5 animate-spin" />
                                                    ) : (
                                                        <Download className="w-2.5 h-2.5" />
                                                    )}
                                                    {busy ? `${h.binary}: instalando...` : `${h.binary} · Instalar`}
                                                </button>
                                            );
                                        })}
                                    </div>
                                )}
                                {installMessage && (
                                    <p
                                        className={`text-[10px] font-mono leading-snug px-2 py-1 rounded border ${
                                            installMessage.type === 'ok'
                                                ? 'bg-emerald-500/10 border-emerald-500/30 text-emerald-300'
                                                : 'bg-rose-500/10 border-rose-500/30 text-rose-300'
                                        }`}
                                    >
                                        {installMessage.text}
                                    </p>
                                )}
                                {loginResult && (
                                    <div className="p-2.5 rounded-lg border border-aegis-cyan/30 bg-aegis-cyan/10 space-y-1.5 text-[10px] font-mono">
                                        <p className="text-white/90">{loginResult.message}</p>
                                        {loginResult.device_code && (
                                            <p className="text-amber-300">
                                                Código: <span className="font-bold select-all">{loginResult.device_code}</span>
                                            </p>
                                        )}
                                        {isSafeHttpUrl(loginResult.auth_url) && (
                                            <a
                                                href={isSafeHttpUrl(loginResult.auth_url)!}
                                                target="_blank"
                                                rel="noopener noreferrer"
                                                className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded border border-aegis-cyan/50 bg-aegis-cyan/20 text-aegis-cyan hover:bg-aegis-cyan/30 transition"
                                            >
                                                Abrir enlace de autenticación
                                                <ExternalLink className="w-3 h-3" />
                                            </a>
                                        )}
                                    </div>
                                )}
                            </div>
                        );
                    })()}

                    <div className="space-y-2 pt-2 border-t border-white/10">
                        <div className="flex flex-wrap items-center justify-between gap-2">
                            <p className="text-[10px] font-mono uppercase tracking-wider text-white/40 flex items-center gap-1.5">
                                <KeyRound className="w-3 h-3 text-aegis-cyan" /> OpenAI Gateway (/v1) · {isEn ? 'Virtual Keys (inference only)' : 'Virtual Keys (solo inferencia)'}
                            </p>
                            <div className="flex items-center gap-1 shrink-0">
                                {(['curl', 'python', 'node'] as const).map((kind) => (
                                    <button
                                        key={kind}
                                        type="button"
                                        onClick={() => {
                                            const origin = typeof window !== 'undefined' ? window.location.origin : 'http://localhost:8000';
                                            const key = createdRawKey || 'sk-aegis-your-virtual-key';
                                            const snippet =
                                                kind === 'curl'
                                                    ? `curl ${origin}/v1/chat/completions -H "Authorization: Bearer ${key}" -H "Content-Type: application/json" -d '{"model":"auto","messages":[{"role":"user","content":"Hello!"}]}'`
                                                    : kind === 'python'
                                                    ? `from openai import OpenAI\nclient = OpenAI(base_url="${origin}/v1", api_key="${key}")\nresp = client.chat.completions.create(model="auto", messages=[{"role":"user","content":"Hello!"}])\nprint(resp.choices[0].message.content)`
                                                    : `import OpenAI from "openai";\nconst client = new OpenAI({ baseURL: "${origin}/v1", apiKey: "${key}" });\nconst resp = await client.chat.completions.create({ model: "auto", messages: [{ role: "user", content: "Hello!" }] });\nconsole.log(resp.choices[0].message.content);`;
                                            void navigator.clipboard.writeText(snippet);
                                            setCopiedSnippet(kind);
                                            setTimeout(() => setCopiedSnippet(null), 1500);
                                        }}
                                        className="inline-flex items-center gap-1 px-2 py-0.5 rounded border border-white/10 bg-white/5 text-[9px] font-mono text-white/60 hover:text-aegis-cyan hover:border-aegis-cyan/40 transition"
                                        title={`Copy ${kind} example for /v1/chat/completions`}
                                    >
                                        {copiedSnippet === kind ? <Check className="w-2.5 h-2.5 text-emerald-400" /> : <Copy className="w-2.5 h-2.5" />}
                                        {copiedSnippet === kind ? (isEn ? 'Copied' : 'Copiado') : kind}
                                    </button>
                                ))}
                            </div>
                        </div>
                        <div className="flex items-center gap-1.5">
                            <input
                                type="text"
                                value={newKeyLabel}
                                onChange={(e) => setNewKeyLabel(e.target.value)}
                                placeholder="Label (e.g. IDE, scripts)"
                                className="flex-1 min-w-0 px-2.5 py-1.5 rounded-lg bg-black/30 border border-white/10 text-xs font-mono text-white placeholder-white/30 focus:outline-none focus:border-aegis-cyan"
                            />
                            <button
                                type="button"
                                onClick={() => void createVirtualKey()}
                                disabled={creatingKey}
                                className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg border border-aegis-cyan/40 bg-aegis-cyan/10 text-aegis-cyan hover:bg-aegis-cyan/20 text-[11px] font-mono transition disabled:opacity-40"
                            >
                                <Plus className="w-3 h-3" />
                                Create
                            </button>
                        </div>
                        {createdRawKey && (
                            <div className="flex items-center justify-between gap-2 px-2.5 py-2 rounded-lg bg-emerald-500/10 border border-emerald-500/30 text-[10px] font-mono">
                                <span className="text-emerald-200 truncate select-all">{createdRawKey}</span>
                                <button
                                    type="button"
                                    onClick={() => {
                                        void navigator.clipboard.writeText(createdRawKey);
                                        setCopiedRawKey(true);
                                    }}
                                    className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-emerald-500/20 text-emerald-100 shrink-0"
                                >
                                    {copiedRawKey ? <Check className="w-3 h-3" /> : <Copy className="w-3 h-3" />}
                                    {copiedRawKey ? 'Copied' : 'Copy'}
                                </button>
                            </div>
                        )}
                        {virtualKeys.filter((k) => !k.revoked).length > 0 && (
                            <div className="space-y-1">
                                {virtualKeys
                                    .filter((k) => !k.revoked)
                                    .map((k) => (
                                        <div
                                            key={k.key_id}
                                            className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-lg bg-black/30 border border-white/5 text-[11px] font-mono"
                                        >
                                            <div className="min-w-0 truncate">
                                                <span className="text-white/85">{k.label}</span>
                                                <span className="ml-2 text-[10px] text-white/40">{k.scope}</span>
                                            </div>
                                            <button
                                                type="button"
                                                onClick={() => void revokeVirtualKey(k.key_id)}
                                                className="p-1 rounded text-white/40 hover:text-rose-400 hover:bg-rose-500/10 transition"
                                                title="Revoke key"
                                            >
                                                <Trash2 className="w-3 h-3" />
                                            </button>
                                        </div>
                                    ))}
                            </div>
                        )}
                    </div>
                </>
            )}
        </div>
    );
};
