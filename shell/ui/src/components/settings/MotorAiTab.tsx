import React, { useState, useEffect, useCallback } from 'react';
import { Cpu, Globe, Loader2, Shield, Server, Zap, Box, Terminal, Activity, Info, ChevronDown, ChevronUp, Cloud } from 'lucide-react';
import { useShallow } from 'zustand/react/shallow';
import { useAegisStore } from '../../store/useAegisStore';
import { useTranslation } from '../../i18n';
import { PROVIDER_PRESETS, ProviderType } from '../../constants/enginePresets';
import TenantKeyManager from '../RouterConfig/TenantKeyManager';
import GlobalKeyManager from '../RouterConfig/GlobalKeyManager';
import { GlobalProviderEntry } from './personaUtils';
import { InferenceModeSelector } from './InferenceModeSelector';
import { RouterInspector } from './RouterInspector';

export const MotorAiTab: React.FC<{ tenantId: string; sessionKey: string; openConnect?: boolean }> = ({ tenantId, sessionKey, openConnect }) => {
    const { t } = useTranslation();
    const { lastRoutingInfo, lastError } = useAegisStore(
        useShallow((s) => ({ lastRoutingInfo: s.lastRoutingInfo, lastError: s.lastError })),
    );
    const { isOwner, isAdmin } = useAegisStore(
        useShallow((s) => ({ isOwner: s.isOwner, isAdmin: s.isAdmin })),
    );

    const [globalProviders, setGlobalProviders] = useState<GlobalProviderEntry[]>([]);
    const [agyStatus, setAgyStatus] = useState<{
        sdk_installed: boolean;
        version: string;
        mode: string;
        use_antigravity_sdk: boolean;
        pending_outbox_count: number;
    } | null>(null);
    const [isTogglingAgy, setIsTogglingAgy] = useState(false);
    const [showAdvancedAgy, setShowAdvancedAgy] = useState(false);
    const [isLoading, setIsLoading] = useState(true);

    const getHeaders = useCallback(() => ({
        'Content-Type': 'application/json',
        'x-citadel-tenant': tenantId,
        'x-citadel-key': sessionKey,
    }), [tenantId, sessionKey]);

    useEffect(() => {
        const fetchMotorData = async () => {
            try {
                const [provRes, agyRes] = await Promise.all([
                    fetch('/api/router/keys/global', { headers: getHeaders() }),
                    fetch('/api/antigravity/status', { headers: getHeaders() }),
                ]);
                if (provRes.ok) {
                    const data = await provRes.json();
                    setGlobalProviders(data.keys || []);
                }
                if (agyRes.ok) {
                    const agyData = await agyRes.json();
                    setAgyStatus(agyData);
                }
            } catch (err) {
                console.error('Fetch motor data error:', err);
            } finally {
                setIsLoading(false);
            }
        };
        fetchMotorData();
    }, [getHeaders]);

    const handleToggleAgySdk = async () => {
        if (!agyStatus || isTogglingAgy) return;
        const nextVal = !agyStatus.use_antigravity_sdk;
        setIsTogglingAgy(true);
        try {
            const res = await fetch('/api/antigravity/config', {
                method: 'POST',
                headers: getHeaders(),
                body: JSON.stringify({ use_antigravity_sdk: nextVal }),
            });
            if (res.ok) {
                setAgyStatus((prev) => (prev ? { ...prev, use_antigravity_sdk: nextVal } : prev));
            }
        } catch (err) {
            console.error('Toggle Antigravity SDK error:', err);
        } finally {
            setIsTogglingAgy(false);
        }
    };

    if (isLoading) {
        return (
            <div className="flex items-center justify-center py-12" role="status" aria-live="polite" aria-label="Cargando configuración de motor">
                <Loader2 className="w-6 h-6 text-aegis-cyan animate-spin" />
            </div>
        );
    }

    const engineStatusBadge = (() => {
        if (lastError?.includes('401') || lastError?.includes('AUTH')) {
            return { icon: '❌', text: 'Error de autenticación', color: 'text-red-400' };
        }
        if (lastRoutingInfo) {
            return { icon: '✅', text: `Operativo — ${lastRoutingInfo.provider} / ${lastRoutingInfo.model_id}`, color: 'text-green-400' };
        }
        return { icon: '⚠️', text: 'Configurado, sin verificar', color: 'text-amber-400' };
    })();

    const getProviderIcon = (prov: string) => {
        switch (prov) {
            case 'openai': return <Globe className="w-4 h-4 text-aegis-cyan" />;
            case 'anthropic': return <Zap className="w-4 h-4 text-amber-400" />;
            case 'groq': return <Activity className="w-4 h-4 text-green-400" />;
            case 'grok': return <Box className="w-4 h-4 text-purple-400" />;
            case 'openrouter': return <Globe className="w-4 h-4 text-blue-400" />;
            case 'ollama': return <Server className="w-4 h-4 text-emerald-400" />;
            case 'ollama_cloud': return <Cloud className="w-4 h-4 text-sky-400" />;
            case 'gemini': return <Shield className="w-4 h-4 text-red-400" />;
            case 'custom': return <Terminal className="w-4 h-4 text-indigo-400" />;
            default: return <Cpu className="w-4 h-4 text-white/40" />;
        }
    };

    return (
        <div className="space-y-6">
            <InferenceModeSelector tenantId={tenantId} sessionKey={sessionKey} />
            <RouterInspector tenantId={tenantId} sessionKey={sessionKey} />
            {/* Active Engine Banner */}
            <div className="p-4 bg-aegis-cyan/5 border border-aegis-cyan/20 rounded-xl relative overflow-hidden">
                <div className="absolute top-0 right-0 p-2 opacity-5">
                    <Cpu className="w-16 h-16 text-aegis-cyan" />
                </div>
                <p className="text-[10px] font-mono text-white/40 uppercase tracking-widest mb-2">
                    {t('current_engine')}
                </p>
                <p className="text-sm font-mono text-aegis-cyan font-bold uppercase">
                    {lastRoutingInfo ? `${lastRoutingInfo.provider} / ${lastRoutingInfo.model_id}` : 'Cognitive Router v3'}
                </p>
                <p className={`text-[10px] font-mono mt-2 ${engineStatusBadge.color} flex items-center gap-1.5 uppercase`}>
                    <span>{engineStatusBadge.icon}</span> <span>{engineStatusBadge.text}</span>
                </p>
            </div>

            {/* Personal API Keys Manager (first-class for simple onboarding) */}
            <div className="pt-1">
                <TenantKeyManager
                    tenantId={tenantId}
                    sessionKey={sessionKey}
                    initialTab={openConnect ? 'connect' : 'keys'}
                />
            </div>

            {/* Global Providers Section — owner/admin can manage them directly */}
            {(isOwner || isAdmin) ? (
                <GlobalKeyManager tenantId={tenantId} sessionKey={sessionKey} />
            ) : (
            <div className="space-y-4">
                <div>
                    <h3 className="text-xs font-mono font-bold tracking-widest uppercase text-white/80">
                        Proveedores del Sistema (Global)
                    </h3>
                    <p className="text-[9px] font-mono text-white/30 uppercase mt-0.5">
                        Disponibles automáticamente para tu asistente
                    </p>
                </div>

                {globalProviders.length === 0 ? (
                    <div className="p-6 border border-dashed border-white/10 rounded-2xl bg-white/2 text-center text-xs font-mono text-white/30 uppercase tracking-widest">
                        Sin proveedores globales disponibles
                    </div>
                ) : (
                    <div className="grid grid-cols-1 sm:grid-cols-2 gap-4">
                        {globalProviders.map(p => {
                            const isRateLimited = p.rate_limited_until && new Date(p.rate_limited_until) > new Date();
                            const presetLabel = PROVIDER_PRESETS[p.provider as ProviderType]?.label ?? p.provider;
                            return (
                                <div key={p.key_id} className={`p-4 rounded-xl border bg-white/[0.02] transition-all flex flex-col gap-2 ${p.is_active ? 'border-white/10' : 'border-white/5 opacity-50'}`}>
                                    <div className="flex items-center justify-between">
                                        <div className="flex items-center gap-2">
                                            <div className="p-1.5 rounded bg-white/5">{getProviderIcon(p.provider)}</div>
                                            <span className="text-xs font-mono font-bold uppercase text-white/80">{p.label || presetLabel}</span>
                                        </div>
                                        <div className="flex items-center gap-1.5">
                                            {isRateLimited && (
                                                <span className="px-1.5 py-0.5 rounded text-[8px] font-mono uppercase bg-yellow-500/10 border border-yellow-500/30 text-yellow-400">
                                                    Limited
                                                </span>
                                            )}
                                            <span className={`px-1.5 py-0.5 rounded text-[8px] font-mono uppercase font-bold border ${p.is_active ? 'bg-green-500/10 border-green-500/30 text-green-400' : 'bg-red-500/10 border-red-500/30 text-red-400'}`}>
                                                {p.is_active ? 'Activo' : 'Inactivo'}
                                            </span>
                                        </div>
                                    </div>
                                    {p.active_models && p.active_models.length > 0 && (
                                        <div className="text-[9px] font-mono text-white/30 truncate uppercase tracking-wide" title={p.active_models.join(', ')}>
                                            Modelos: {p.active_models.slice(0, 3).join(', ')}
                                            {p.active_models.length > 3 && ` (+${p.active_models.length - 3})`}
                                        </div>
                                    )}
                                </div>
                            );
                        })}
                    </div>
                )}

                <div className="flex items-start gap-2 p-3 bg-white/5 border border-white/5 rounded-xl text-[9px] font-mono text-white/30 uppercase tracking-widest leading-loose">
                    <Info className="w-4 h-4 text-aegis-cyan shrink-0 mt-0.5" />
                    <span>Si tus propias llaves se quedan sin cuota, el sistema alterna automáticamente con las globales activas.</span>
                </div>
            </div>
            )}

            {/* Advanced collapsible Antigravity SDK integration */}
            <div className="rounded-xl border border-white/10 bg-white/[0.02] overflow-hidden">
                <button
                    type="button"
                    onClick={() => setShowAdvancedAgy((v) => !v)}
                    aria-expanded={showAdvancedAgy}
                    aria-controls="advanced-agy-panel"
                    className="w-full p-4 flex items-center justify-between text-left hover:bg-white/[0.03] transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-aegis-cyan"
                >
                    <div className="flex items-center gap-2.5">
                        <Zap className="w-4 h-4 text-aegis-purple" />
                        <div>
                            <div className="text-xs font-mono font-bold uppercase tracking-wider text-white/80">
                                Integración avanzada: Google Antigravity SDK
                            </div>
                            <div className="text-[11px] text-white/40">
                                {agyStatus?.use_antigravity_sdk ? 'Activo para subagentes complejos' : 'Opcional para delegar tareas a tu IDE'}
                            </div>
                        </div>
                    </div>
                    {showAdvancedAgy ? <ChevronUp className="w-4 h-4 text-white/40" /> : <ChevronDown className="w-4 h-4 text-white/40" />}
                </button>
                {showAdvancedAgy && (
                    <div id="advanced-agy-panel" className="p-4 pt-2 border-t border-white/5 flex items-start justify-between gap-4">
                        <div className="space-y-1">
                            {agyStatus?.sdk_installed ? (
                                <span className="inline-block px-2 py-0.5 rounded-full text-[9px] font-mono bg-emerald-500/15 border border-emerald-500/30 text-emerald-300">
                                    SDK v{agyStatus.version} Detectado
                                </span>
                            ) : (
                                <span className="inline-block px-2 py-0.5 rounded-full text-[9px] font-mono bg-amber-500/15 border border-amber-500/30 text-amber-300">
                                    No detectado
                                </span>
                            )}
                            <p className="text-[11px] text-white/60 leading-relaxed">
                                Delega proyectos y subagentes a <span className="text-aegis-cyan font-mono">google-antigravity</span> en lugar de consumir tokens del chat.
                            </p>
                        </div>
                        <button
                            type="button"
                            onClick={handleToggleAgySdk}
                            disabled={isTogglingAgy}
                            className={`px-3.5 py-2 rounded-xl border text-xs font-mono font-bold uppercase tracking-wider transition-all shrink-0 ${
                                agyStatus?.use_antigravity_sdk
                                    ? 'bg-aegis-cyan/20 border-aegis-cyan text-aegis-cyan'
                                    : 'bg-white/5 border-white/15 text-white/50 hover:text-white'
                            }`}
                        >
                            {agyStatus?.use_antigravity_sdk ? '⚡ Activo' : 'Desactivado'}
                        </button>
                    </div>
                )}
            </div>
        </div>
    );
};

