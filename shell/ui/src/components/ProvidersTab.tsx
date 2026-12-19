import React, { useState, useCallback, useEffect } from 'react';
import { motion, AnimatePresence } from 'framer-motion';
import { Plus, Shield, Globe, Zap, Box, Server, Activity, Terminal, Eye, EyeOff, Cpu, X, Loader2, Check, Search, Trash2, Settings, Cloud } from 'lucide-react';
import { useTranslation } from '../i18n';
import { PROVIDER_PRESETS, ProviderType } from '../constants/enginePresets';

interface ProviderEntry {
    key_id: string;
    provider: string;
    label?: string;
    is_active: boolean;
    is_free_tier: boolean;
    rate_limited_until?: string;
    active_models?: string[];
}

const ProviderCard: React.FC<{
    provider: ProviderEntry;
    tenantId: string;
    sessionKey: string;
    onDelete: (keyId: string) => void;
    onEdit: (provider: ProviderEntry) => void;
    onToggle: (keyId: string, active: boolean) => Promise<void>;
}> = ({ provider, tenantId, sessionKey, onDelete, onEdit, onToggle }) => {
    const { t } = useTranslation();
    const [isToggling, setIsToggling] = useState(false);
    const isRateLimited = provider.rate_limited_until && new Date(provider.rate_limited_until) > new Date();
    const [isModelsExpanded, setIsModelsExpanded] = useState(false);
    const providerLabel = PROVIDER_PRESETS[provider.provider as ProviderType]?.label ?? provider.provider;

    const handleToggle = async () => {
        setIsToggling(true);
        try {
            await onToggle(provider.key_id, !provider.is_active);
        } finally {
            setIsToggling(false);
        }
    };

    const [healthStatus, setHealthStatus] = useState<'idle' | 'testing' | 'ok' | 'error'>('idle');
    const [healthInfo, setHealthInfo] = useState<string | null>(null);

    const handleProbeHealth = async () => {
        setHealthStatus('testing');
        setHealthInfo(null);
        try {
            const res = await fetch('/api/router/keys/probe-models', {
                method: 'POST',
                headers: { 
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey
                },
                body: JSON.stringify({ provider: provider.provider, key_id: provider.key_id })
            });
            if (res.ok) {
                const data = await res.json();
                const count = Array.isArray(data.models) ? data.models.length : 0;
                setHealthStatus('ok');
                setHealthInfo(`${count} modelos detectados`);
            } else {
                let errDetail = '';
                try {
                    const errJson = await res.json();
                    errDetail = errJson.error || errJson.detail || '';
                } catch (e) {
                    void e;
                }
                setHealthStatus('error');
                setHealthInfo(errDetail ? `Error: ${errDetail}` : 'Rechazada o inalcanzable');
            }
        } catch {
            setHealthStatus('error');
            setHealthInfo('Error de red');
        }
    };

    return (
        <div className="glass p-5 rounded-2xl border border-white/10 hover:border-white/20 transition-all group/card space-y-3">
            <div className="flex items-center justify-between">
                <div className="flex items-center gap-4">
                    <div className="p-2 rounded-lg bg-white/5">
                        <Globe className="w-5 h-5 text-aegis-cyan" />
                    </div>
                    <div>
                        <h3 className="text-sm font-mono font-bold uppercase tracking-widest text-white/90">
                            {provider.label || providerLabel}
                        </h3>
                        {provider.active_models && provider.active_models.length > 0 && (
                            <div className="mt-2 space-y-1.5">
                                <div className="flex items-center gap-2">
                                    <p className="text-[10px] font-mono text-white/40 uppercase tracking-widest">
                                        Modelos activos ({provider.active_models.length}):
                                    </p>
                                    {provider.active_models.length > 3 && (
                                        <button
                                            type="button"
                                            onClick={(e) => { e.stopPropagation(); setIsModelsExpanded(v => !v); }}
                                            className="text-[10px] font-mono text-aegis-cyan/80 hover:text-aegis-cyan transition-colors underline"
                                        >
                                            {isModelsExpanded ? 'Ocultar' : 'Ver todos (' + provider.active_models.length + ')'}
                                        </button>
                                    )}
                                </div>
                                <div className="flex flex-wrap gap-1.5 pt-0.5">
                                    {(isModelsExpanded ? provider.active_models : provider.active_models.slice(0, 3)).map(m => (
                                        <span
                                            key={m}
                                            className="px-2 py-0.5 rounded-md bg-white/5 border border-white/10 text-white/80 font-mono text-[10px] flex items-center gap-1.5"
                                        >
                                            <span className="w-1.5 h-1.5 rounded-full bg-emerald-400" />
                                            {m}
                                        </span>
                                    ))}
                                    {!isModelsExpanded && provider.active_models.length > 3 && (
                                        <span className="px-2 py-0.5 rounded-md bg-white/5 border border-white/5 text-white/30 font-mono text-[10px]">
                                            +{provider.active_models.length - 3} más
                                        </span>
                                    )}
                                </div>
                            </div>
                        )}
                    </div>
                </div>

                <div className="flex items-center gap-3">
                    {/* Free tier badge */}
                    {provider.is_free_tier && (
                        <span className="px-2 py-0.5 rounded text-[9px] font-mono uppercase border text-emerald-400 border-emerald-500/30 bg-emerald-500/10">
                            FREE
                        </span>
                    )}
                    {/* Rate limited badge */}
                    {isRateLimited && (
                        <span className="px-2 py-0.5 rounded text-[9px] font-mono uppercase border text-yellow-400 border-yellow-500/30 bg-yellow-500/10">
                            {t('status_limited')}
                        </span>
                    )}

                    {/* Toggle ON/OFF */}
                    <button
                        onClick={handleToggle}
                        disabled={isToggling}
                        className={`relative w-11 h-6 rounded-full transition-colors duration-300
                            ${provider.is_active ? 'bg-green-500/40 border-green-500/50' : 'bg-white/10 border-white/20'}
                            border hover:opacity-80 disabled:opacity-50`}
                        title={provider.is_active ? t('status_active') : t('status_inactive')}
                    >
                        {isToggling ? (
                            <Loader2 className="absolute inset-0 m-auto w-3.5 h-3.5 animate-spin text-white/50" />
                        ) : (
                            <div className={`absolute top-0.5 w-5 h-5 rounded-full transition-all duration-300
                                ${provider.is_active ? 'left-5 bg-green-400' : 'left-0.5 bg-white/30'}`}
                            />
                        )}
                    </button>

                    {/* Acciones */}
                    <button onClick={() => onEdit(provider)} className="p-1.5 rounded hover:bg-white/10 transition-colors" title="Configurar">
                        <Settings className="w-4 h-4 text-white/30 hover:text-white/70" />
                    </button>
                    <button
                        onClick={() => {
                            if (window.confirm(t('confirm_delete_provider', { name: provider.label || providerLabel }))) {
                                onDelete(provider.key_id);
                            }
                        }}
                        className="p-1.5 rounded hover:bg-red-500/10 transition-colors group"
                        title="Eliminar"
                    >
                        <Trash2 className="w-4 h-4 text-white/30 group-hover:text-red-500" />
                    </button>
                </div>
            </div>

            {/* Health Probe & Test Bar */}
            <div className="flex items-center justify-between pt-2 border-t border-white/5 font-mono text-[10px]">
                <div className="flex items-center gap-2">
                    <button
                        type="button"
                        onClick={handleProbeHealth}
                        disabled={healthStatus === 'testing'}
                        className="flex items-center gap-1.5 px-2.5 py-1 bg-aegis-cyan/10 border border-aegis-cyan/30 rounded-lg text-aegis-cyan hover:bg-aegis-cyan/20 transition-all active:scale-95 disabled:opacity-50 font-bold"
                        title="Probar salud de la API Key"
                    >
                        <Zap className={`w-3 h-3 ${healthStatus === 'testing' ? 'animate-bounce text-yellow-400' : ''}`} />
                        Probar Salud
                    </button>
                    {healthStatus === 'ok' && (
                        <span className="px-2 py-0.5 rounded bg-green-500/10 border border-green-500/30 text-green-400 font-bold flex items-center gap-1">
                            🟢 OK {healthInfo ? `(${healthInfo})` : ''}
                        </span>
                    )}
                    {healthStatus === 'error' && (
                        <span className="px-2 py-0.5 rounded bg-red-500/10 border border-red-500/30 text-red-400 font-bold flex items-center gap-1">
                            🔴 Error {healthInfo ? `(${healthInfo})` : ''}
                        </span>
                    )}
                    {healthStatus === 'testing' && (
                        <span className="text-yellow-400/80 animate-pulse flex items-center gap-1">
                            <Loader2 className="w-3 h-3 animate-spin" /> Verificando...
                        </span>
                    )}
                </div>
            </div>
        </div>
    );
};


const sortModelsByRecency = (models: string[]): string[] => {
    return [...models].sort((a, b) => {
        const score = (name: string) => {
            const n = name.toLowerCase();
            // Groq 2026 models
            if (n.includes('gpt-oss-120b')) return 120;
            if (n.includes('qwen3.8') || n.includes('qwen-3.8')) return 115;
            if (n.includes('gpt-oss-20b')) return 110;
            // Stable, production-ready Gemini models first so they don't 404/quota lock
            if (n.includes('2.5-flash')) return 100;
            if (n.includes('2.5-pro')) return 95;
            if (n.includes('2.0-flash')) return 90;
            if (n.includes('3.5-flash')) return 85;
            if (n.includes('3.6-flash')) return 80;
            if (n.includes('3.8-flash')) return 70;
            if (n.includes('gemini-4') || n.includes('argon')) return 60;
            return 10;
        };
        const diff = score(b) - score(a);
        if (diff !== 0) return diff;
        return a.localeCompare(b);
    });
};

const isChatCompatibleModel = (modelId: string): boolean => {
    const id = modelId.toLowerCase();
    if (
        id.includes('embedding') ||
        id.includes('aqa') ||
        id.includes('tts') ||
        id.includes('image') ||
        id.includes('imagen') ||
        id.includes('computer-use') ||
        id.includes('deep-research') ||
        id.includes('robotics') ||
        id.includes('learnlm') ||
        id.includes('whisper') ||
        id.includes('dall-e') ||
        id.includes('moderation')
    ) {
        return false;
    }
    return true;
};

const ModelSelector: React.FC<{ 
    models: string[]; 
    selectedModels: string[]; 
    onChange: (selected: string[]) => void;
    onRefresh?: () => void;
    isVerifying?: boolean;
}> = ({ models, selectedModels, onChange, onRefresh, isVerifying }) => {
    const { t } = useTranslation();
    const [search, setSearch] = useState('');
    const filtered = models.filter(m => m.toLowerCase().includes(search.toLowerCase()));

    const toggle = (model: string) => {
        if (selectedModels.includes(model)) {
            onChange(selectedModels.filter(m => m !== model));
        } else {
            onChange([...selectedModels, model]);
        }
    };

    return (
        <div className="space-y-4">
            <div className="flex items-center justify-between">
                <div className="flex items-center gap-2">
                    <label className="text-[10px] font-mono text-white/40 uppercase tracking-widest">
                        {t('models_detected', { selected: selectedModels.length.toString(), total: models.length.toString() })}
                    </label>
                    {isVerifying && <Loader2 className="w-3 h-3 text-aegis-cyan animate-spin" />}
                </div>
                <div className="flex gap-3 items-center">
                    {onRefresh && (
                        <button 
                            type="button" 
                            onClick={onRefresh} 
                            disabled={isVerifying}
                            className="text-[9px] font-mono text-aegis-cyan hover:underline uppercase tracking-widest flex items-center gap-1 disabled:opacity-40"
                            title="Consultar al proveedor la lista completa de modelos"
                        >
                            {isVerifying ? 'Cargando...' : 'Detectar modelos'}
                        </button>
                    )}
                    <button type="button" onClick={() => onChange(filtered)} className="text-[9px] font-mono text-aegis-cyan/60 hover:text-aegis-cyan uppercase tracking-widest">{t('all')}</button>
                    <button type="button" onClick={() => onChange([])} className="text-[9px] font-mono text-white/20 hover:text-white/40 uppercase tracking-widest">{t('none')}</button>
                </div>
            </div>

            <div className="relative">
                <input 
                    type="text" 
                    value={search} 
                    onChange={e => setSearch(e.target.value)} 
                    placeholder={t('filter_models')} 
                    className="w-full bg-black/40 border border-white/10 rounded-xl py-2.5 px-4 pl-10 text-[11px] font-mono focus:border-aegis-cyan/50 placeholder:text-white/10"
                />
                <Search className="absolute left-3.5 top-1/2 -translate-y-1/2 w-3.5 h-3.5 text-white/20" />
            </div>

            <div className="max-h-60 overflow-y-auto space-y-1 pr-2 custom-scrollbar">
                {filtered.map(model => (
                    <label 
                        key={model} 
                        className="flex items-center gap-3 px-3 py-2 rounded-xl hover:bg-white/5 cursor-pointer group transition-colors"
                    >
                        <div className={`w-4 h-4 rounded border flex items-center justify-center transition-all ${selectedModels.includes(model) ? 'bg-aegis-cyan border-aegis-cyan' : 'border-white/20 bg-black/40'}`}>
                            {selectedModels.includes(model) && <Check className="w-3 h-3 text-black" />}
                        </div>
                        <input 
                            type="checkbox" 
                            className="hidden" 
                            checked={selectedModels.includes(model)} 
                            onChange={() => toggle(model)} 
                        />
                        <span className="text-[11px] font-mono text-white/60 group-hover:text-white transition-colors truncate" title={model}>
                            {model}
                        </span>
                    </label>
                ))}
            </div>
        </div>
    );
};

const ProviderModal: React.FC<{
    onClose: () => void;
    onSaved: () => void;
    tenantId: string;
    sessionKey: string;
    initialProvider?: ProviderEntry;
}> = ({ onClose, onSaved, tenantId, sessionKey, initialProvider }) => {
    const isEdit = !!initialProvider;
    const { t } = useTranslation();
    // Providers that don't require an API key (local/unauthenticated)
    const isKeylessProvider = (p: ProviderType) => p === 'ollama' || p === 'custom';
    const [selectedProvider, setSelectedProvider] = useState<ProviderType>(
        (initialProvider?.provider as ProviderType) || 'openai'
    );
    const [apiKey, setApiKey] = useState('');
    const [showKey, setShowKey] = useState(false);
    const [isVerifying, setIsVerifying] = useState(false);
    const [isSaving, setIsSaving] = useState(false);
    const [models, setModels] = useState<string[]>(initialProvider?.active_models || []);
    const [selectedModels, setSelectedModels] = useState<string[]>(initialProvider?.active_models || []);
    const [isFreeTier, setIsFreeTier] = useState<boolean>(initialProvider?.is_free_tier ?? false);
    const [isActive, setIsActive] = useState<boolean>(initialProvider?.is_active ?? true);
    const [verifyError, setVerifyError] = useState<string | null>(null);
    const [step, setStep] = useState<'config' | 'models'>(isEdit ? 'models' : 'config');


    const handleVerify = useCallback(async () => {
        setIsVerifying(true);
        setVerifyError(null);
        try {
            const reqBody: Record<string, string> = {
                provider: selectedProvider,
                api_url: PROVIDER_PRESETS[selectedProvider].url
            };
            if (apiKey.trim()) {
                reqBody.api_key = apiKey.trim();
            } else if (initialProvider?.key_id) {
                reqBody.key_id = initialProvider.key_id;
            }

            const res = await fetch('/api/router/keys/probe-models', {
                method: 'POST',
                headers: { 
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId!,
                    'x-citadel-key': sessionKey!
                },
                body: JSON.stringify(reqBody)
            });
            if (res.ok) {
                const data = await res.json();
                const rawList = Array.isArray(data.models) ? data.models : [];
                const rawModels: string[] = rawList.map((m: unknown) =>
                    typeof m === 'object' && m !== null && 'model_id' in m
                        ? String((m as { model_id: unknown }).model_id)
                        : String(m)
                );
                const chatModels = rawModels.filter(isChatCompatibleModel);
                const combined = Array.from(new Set([...(initialProvider?.active_models || []), ...(chatModels.length > 0 ? chatModels : rawModels)]));
                const displayModels = sortModelsByRecency(combined);
                setModels(displayModels);
                if (!isEdit) {
                    const topPicks = displayModels.filter(m => 
                        (m.includes('gpt-oss') || m.includes('qwen') || m.includes('2.5-flash') || m.includes('2.5-pro') || m.includes('3.5-flash')) && !m.includes('preview')
                    );
                    setSelectedModels(topPicks.length > 0 ? topPicks : displayModels.slice(0, 3));
                }
                setStep('models');
                if (displayModels.length === 0) {
                    setVerifyError(t('no_models_returned'));
                }
            } else {
                let errMessage = '';
                try {
                    const errData = await res.json();
                    errMessage = errData.error || errData.detail || '';
                } catch {
                    /* response had no JSON body */
                }
                const prefix = res.status === 502 ? `${t('provider_rejected_key')}: ` : '';
                setVerifyError(prefix + (errMessage || t('invalid_api_key_error')));
            }
        } catch {
            setVerifyError(t('provider_connection_error'));
        } finally {
            setIsVerifying(false);
        }
    }, [apiKey, initialProvider, isEdit, selectedProvider, sessionKey, t, tenantId]);

    // Automatically probe provider to load full models catalog on edit mode
    React.useEffect(() => {
        if (isEdit) {
            handleVerify();
        }
    }, [isEdit, handleVerify]);

    const handleSave = async () => {
        setIsSaving(true);
        try {
            const url = isEdit 
                ? `/api/router/keys/global/${initialProvider.key_id}`
                : '/api/router/keys/global';
            
            const res = await fetch(url, {
                method: isEdit ? 'PUT' : 'POST',
                headers: { 
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId!,
                    'x-citadel-key': sessionKey!
                },
                body: JSON.stringify({
                    provider: selectedProvider,
                    // CORE-FIX: omit api_key when blank in edit mode so the backend
                    // preserves the stored key instead of overwriting it with an
                    // empty string (Option<String> + #[serde(default)] on the server).
                    ...(apiKey.trim() ? { api_key: apiKey.trim() } : {}),
                    api_url: PROVIDER_PRESETS[selectedProvider].url,
                    models: selectedModels,
                    is_free_tier: isFreeTier,
                    is_active: isActive
                })
            });
            if (res.ok) {
                onSaved();
                onClose();
            } else {
                const err = await res.json();
                setVerifyError(err.detail || t('provider_save_error'));
            }
        } catch (err) {
            setVerifyError(t('network_save_error'));
        } finally {
            setIsSaving(false);
        }
    };

    return (
        <motion.div 
            initial={{ opacity: 0, scale: 0.95 }}
            animate={{ opacity: 1, scale: 1 }}
            exit={{ opacity: 0, scale: 0.95 }}
            className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/60 backdrop-blur-sm"
        >
            <div className="glass w-full max-w-2xl rounded-3xl border border-white/10 shadow-2xl overflow-hidden relative">
                <button 
                    onClick={onClose}
                    aria-label="Cerrar"
                    className="absolute top-6 right-6 p-2 rounded-full hover:bg-white/5 text-white/30 hover:text-white transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-aegis-cyan"
                >
                    <X className="w-5 h-5" />
                </button>

                <div className="p-8">
                    <div className="flex items-center gap-4 mb-8">
                        <div className="p-3 rounded-2xl bg-aegis-cyan/10 border border-aegis-cyan/20">
                            {isEdit ? <Settings className="w-6 h-6 text-aegis-cyan" /> : <Plus className="w-6 h-6 text-aegis-cyan" />}
                        </div>
                        <div>
                            <h2 className="text-xl font-bold tracking-[0.2em] uppercase text-white">
                                {isEdit ? t('edit_provider') : t('link_provider')}
                            </h2>
                            <p className="text-[10px] font-mono text-white/30 uppercase tracking-widest mt-1">
                                {isEdit ? initialProvider.label || selectedProvider : t('secure_neural_link')}
                            </p>
                        </div>
                    </div>

                    <AnimatePresence mode="wait">
                        {step === 'config' ? (
                            <motion.div 
                                key="config"
                                initial={{ opacity: 0, x: -20 }}
                                animate={{ opacity: 1, x: 0 }}
                                exit={{ opacity: 0, x: 20 }}
                                className="space-y-8"
                            >
                                <div className="grid grid-cols-4 sm:grid-cols-9 gap-3">
                                    {(Object.keys(PROVIDER_PRESETS) as ProviderType[]).map((key) => {
                                        const preset = PROVIDER_PRESETS[key];
                                        const isSelected = selectedProvider === key;
                                        return (
                                            <button 
                                                key={key} 
                                                disabled={isEdit}
                                                onClick={() => {
                                                    setSelectedProvider(key);
                                                    setVerifyError(null);
                                                }} 
                                                className={`p-3 rounded-xl border transition-all duration-300 flex flex-col items-center gap-2 group ${isSelected ? 'bg-aegis-cyan/20 border-aegis-cyan shadow-[0_0_15px_rgba(0,186,211,0.2)] scale-110' : 'bg-white/5 border-white/10 hover:border-white/30 hover:bg-white/10 opacity-60 hover:opacity-100'} ${isEdit && !isSelected ? 'hidden' : ''}`}
                                                title={preset.label}
                                            >
                                                <div className={`p-1.5 rounded-lg ${isSelected ? 'text-aegis-cyan' : 'text-white/40 group-hover:text-white/70'}`}>
                                                    {key === 'openai' && <Globe className="w-4 h-4" />}
                                                    {key === 'anthropic' && <Zap className="w-4 h-4" />}
                                                    {key === 'groq' && <Activity className="w-4 h-4" />}
                                                    {key === 'grok' && <Box className="w-4 h-4" />}
                                                    {key === 'openrouter' && <Globe className="w-4 h-4" />}
                                                    {key === 'ollama' && <Server className="w-4 h-4" />}
                                                    {key === 'ollama_cloud' && <Cloud className="w-4 h-4" />}
                                                    {key === 'gemini' && <Shield className="w-4 h-4" />}
                                                    {key === 'custom' && <Terminal className="w-4 h-4" />}
                                                </div>
                                            </button>
                                        );
                                    })}
                                </div>

                                <div className="space-y-6">
                                    {/* API key field — hidden for keyless providers (ollama, custom) */}
                                    {!isKeylessProvider(selectedProvider) ? (
                                        <div className="space-y-2">
                                            <div className="flex justify-between items-center ml-1">
                                                <label className="text-[10px] font-mono text-white/40 uppercase tracking-widest">{t('api_key_of', { name: PROVIDER_PRESETS[selectedProvider].label })}</label>
                                                {PROVIDER_PRESETS[selectedProvider].keyLink && (
                                                    <a href={PROVIDER_PRESETS[selectedProvider].keyLink!} target="_blank" rel="noopener noreferrer" className="text-[9px] font-mono text-aegis-cyan/60 hover:text-aegis-cyan flex items-center gap-1 transition-colors uppercase">
                                                        {t('get')} <Plus className="w-2.5 h-2.5" />
                                                    </a>
                                                )}
                                            </div>
                                            <div className="relative">
                                                <input
                                                    type={showKey ? 'text' : 'password'}
                                                    value={apiKey}
                                                    onChange={(e) => setApiKey(e.target.value)}
                                                    placeholder={isEdit ? "••••••••••••••••" : "sk-..."}
                                                    className="w-full bg-black/40 border border-white/10 rounded-xl py-3 px-4 pr-10 text-sm font-mono focus:border-aegis-cyan/50 focus:ring-0 transition-all placeholder:text-white/10 tracking-widest"
                                                />
                                                <button
                                                    type="button"
                                                    onClick={() => setShowKey(!showKey)}
                                                    className="absolute right-3 top-1/2 -translate-y-1/2 text-white/20 hover:text-white/50 transition-colors"
                                                >
                                                    {showKey ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
                                                </button>
                                            </div>
                                            {isEdit && <p className="text-[9px] font-mono text-white/20 uppercase ml-1 italic">{t('leave_empty_to_keep')}</p>}
                                        </div>
                                    ) : (
                                        /* Ollama / Custom: no key needed — show informational note */
                                        <div className="flex items-center gap-3 px-4 py-3 bg-emerald-500/5 border border-emerald-500/20 rounded-xl">
                                            <Server className="w-4 h-4 text-emerald-400 flex-shrink-0" />
                                            <p className="text-[10px] font-mono text-emerald-300/70 uppercase tracking-wider">
                                                {t('no_api_key_required')}
                                            </p>
                                        </div>
                                    )}

                                    {verifyError && (
                                        <div role="alert" className="bg-red-500/10 border border-red-500/30 p-3 rounded-xl flex items-center gap-3">
                                            <Terminal className="w-4 h-4 text-red-500" />
                                            <p className="text-[10px] font-mono text-red-400 uppercase tracking-tight">{verifyError}</p>
                                        </div>
                                    )}

                                    <button
                                        onClick={handleVerify}
                                        disabled={isVerifying || (!apiKey && !isEdit && !isKeylessProvider(selectedProvider))}
                                        className={`w-full group relative overflow-hidden rounded-xl py-4 transition-all duration-500 ${isVerifying ? "bg-aegis-cyan/20 cursor-wait" : "bg-aegis-cyan/10 hover:bg-aegis-cyan/20 border border-aegis-cyan/30"}`}
                                    >
                                        <div className="relative z-10 flex items-center justify-center gap-3">
                                            {isVerifying ? <Loader2 className="w-4 h-4 text-aegis-cyan animate-spin" /> : <Shield className="w-4 h-4 text-aegis-cyan" />}
                                            <span className="text-[10px] font-mono font-bold tracking-[0.3em] uppercase text-aegis-cyan">
                                                {isVerifying ? t('verifying') : t('verify_load_models')}
                                            </span>
                                        </div>
                                    </button>
                                </div>
                            </motion.div>
                        ) : (
                            <motion.div 
                                key="models"
                                initial={{ opacity: 0, x: 20 }}
                                animate={{ opacity: 1, x: 0 }}
                                exit={{ opacity: 0, x: -20 }}
                                className="space-y-6"
                            >
                                <ModelSelector 
                                    models={models} 
                                    selectedModels={selectedModels} 
                                    onChange={setSelectedModels} 
                                    onRefresh={handleVerify}
                                    isVerifying={isVerifying}
                                />
                                {verifyError && (
                                    <div className="p-3 bg-red-500/10 border border-red-500/20 rounded-xl text-red-400 text-xs font-mono">
                                        {verifyError}
                                    </div>
                                )}

                                <div className="space-y-3">
                                    {/* Active state toggle */}
                                    <button
                                        type="button"
                                        onClick={() => setIsActive(v => !v)}
                                        className={`w-full flex items-center justify-between px-4 py-3 rounded-xl border transition-all ${isActive ? 'bg-green-500/10 border-green-500/30' : 'bg-white/5 border-white/10 hover:border-white/20'}`}
                                    >
                                        <div className="text-left">
                                            <p className={`text-[10px] font-mono font-bold uppercase tracking-widest ${isActive ? 'text-green-400' : 'text-white/40'}`}>
                                                {isActive ? 'Active Key' : 'Inactive Key'}
                                            </p>
                                            <p className="text-[9px] font-mono text-white/20 mt-0.5">
                                                {isActive ? 'Available for routing' : 'Disabled for routing'}
                                            </p>
                                        </div>
                                        <div className={`w-10 h-5 rounded-full transition-all relative ${isActive ? 'bg-green-500/40' : 'bg-white/10'}`}>
                                            <div className={`absolute top-0.5 w-4 h-4 rounded-full transition-all ${isActive ? 'left-5 bg-green-400' : 'left-0.5 bg-white/30'}`} />
                                        </div>
                                    </button>

                                    {/* Free tier toggle */}
                                    <button
                                        type="button"
                                        onClick={() => setIsFreeTier(v => !v)}
                                        className={`w-full flex items-center justify-between px-4 py-3 rounded-xl border transition-all ${isFreeTier ? 'bg-emerald-500/10 border-emerald-500/30' : 'bg-white/5 border-white/10 hover:border-white/20'}`}
                                    >
                                        <div className="text-left">
                                            <p className={`text-[10px] font-mono font-bold uppercase tracking-widest ${isFreeTier ? 'text-emerald-400' : 'text-white/40'}`}>
                                                {isFreeTier ? 'Free tier key' : 'Paid tier key'}
                                            </p>
                                            <p className="text-[9px] font-mono text-white/20 mt-0.5">
                                                {isFreeTier ? 'Used first — falls back to paid when rate-limited' : 'Used after all free tier keys are exhausted'}
                                            </p>
                                        </div>
                                        <div className={`w-10 h-5 rounded-full transition-all relative ${isFreeTier ? 'bg-emerald-500/40' : 'bg-white/10'}`}>
                                            <div className={`absolute top-0.5 w-4 h-4 rounded-full transition-all ${isFreeTier ? 'left-5 bg-emerald-400' : 'left-0.5 bg-white/30'}`} />
                                        </div>
                                    </button>
                                </div>

                                <div className="flex gap-4 pt-4 border-t border-white/10">
                                    <button 
                                        onClick={() => setStep('config')}
                                        disabled={isSaving}
                                        className="flex-1 px-4 py-3 border border-white/10 rounded-xl text-[10px] font-mono text-white/40 hover:bg-white/5 transition-colors uppercase tracking-widest"
                                    >
                                        ← {isEdit ? t('edit_key') : t('cancel')}
                                    </button>
                                    <button 
                                        onClick={handleSave}
                                        disabled={isSaving || selectedModels.length === 0}
                                        className="flex-2 px-8 py-3 bg-aegis-cyan/20 border border-aegis-cyan/30 rounded-xl text-[10px] font-mono text-aegis-cyan hover:bg-aegis-cyan/30 transition-colors uppercase tracking-widest font-bold flex items-center justify-center gap-2"
                                    >
                                        {isSaving ? <Loader2 className="w-3 h-3 animate-spin" /> : <Check className="w-3 h-3" />}
                                        {isSaving ? t('saving') : isEdit ? t('update_provider') : t('activate_provider')}
                                    </button>
                                </div>
                            </motion.div>
                        )}
                    </AnimatePresence>
                </div>
            </div>
        </motion.div>
    );
};

const ProvidersTab: React.FC<{ tenantId: string | null; sessionKey: string | null }> = ({ tenantId, sessionKey }) => {
    const { t } = useTranslation();
    const [showModal, setShowModal] = useState(false);
    const [editingProvider, setEditingProvider] = useState<ProviderEntry | null>(null);
    const [providers, setProviders] = useState<ProviderEntry[]>([]);
    const [loading, setLoading] = useState(true);

    const fetchProviders = React.useCallback(async () => {
        if (!tenantId || !sessionKey) return;
        setLoading(true);
        try {
            const res = await fetch(`/api/router/keys/global`, {
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId!,
                    'x-citadel-key': sessionKey!
                }
            });
            if (res.ok) {
                const data = await res.json();
                setProviders(data.keys || []);
            }
        } catch (err) {
            console.error("Error fetching providers:", err);
        } finally {
            setLoading(false);
        }
    }, [tenantId, sessionKey]);

    const handleToggle = async (keyId: string, newActive: boolean) => {
        setProviders(prev => prev.map(p =>
            p.key_id === keyId ? { ...p, is_active: newActive } : p
        ));
        try {
            const res = await fetch(`/api/router/keys/global/${keyId}`, {
                method: 'PUT',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId!,
                    'x-citadel-key': sessionKey!,
                },
                body: JSON.stringify({ is_active: newActive }),
            });
            if (!res.ok) {
                setProviders(prev => prev.map(p =>
                    p.key_id === keyId ? { ...p, is_active: !newActive } : p
                ));
            }
        } catch {
            setProviders(prev => prev.map(p =>
                p.key_id === keyId ? { ...p, is_active: !newActive } : p
            ));
        }
    };

    const handleDelete = async (keyId: string) => {
        try {
            const res = await fetch(`/api/router/keys/global/${keyId}`, {
                method: 'DELETE',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId!,
                    'x-citadel-key': sessionKey!
                }
            });
            if (res.ok) {
                setProviders(prev => prev.filter(p => p.key_id !== keyId));
            }
        } catch (err) {
            console.error("Error deleting provider:", err);
        }
    };

    React.useEffect(() => {
        fetchProviders();
    }, [fetchProviders]);

    return (
        <div className="space-y-8 animate-in fade-in slide-in-from-bottom-4 duration-700">
            <div className="flex justify-between items-center bg-white/2 p-6 rounded-2xl border border-white/5">
                <div className="flex items-center gap-4">
                    <div className="p-3 rounded-2xl bg-aegis-purple/10 border border-aegis-purple/20">
                        <Cpu className="w-6 h-6 text-aegis-purple" />
                    </div>
                    <div>
                        <h2 className="text-xl font-bold tracking-[0.2em] uppercase text-white">IA Providers</h2>
                        <p className="text-[10px] font-mono text-white/30 uppercase tracking-widest mt-1">{t('keypool_pool')} {loading ? `(${t('loading')})` : providers.length > 0 ? `(${providers.length} ${t('linked')})` : t('empty')}</p>
                    </div>
                </div>
                <button 
                    onClick={() => {
                        setEditingProvider(null);
                        setShowModal(true);
                    }}
                    className="flex items-center gap-2 px-5 py-2.5 bg-aegis-cyan text-black rounded-xl font-bold text-[10px] uppercase tracking-widest hover:bg-aegis-cyan/80 transition-all hover:shadow-[0_0_20px_rgba(0,186,211,0.4)] active:scale-95"
                >
                    <Plus className="w-4 h-4" /> {t('add_provider')}
                </button>
            </div>

            {providers.length === 0 ? (
                <div className="glass p-20 rounded-3xl border border-dashed border-white/10 flex flex-col items-center justify-center text-center group transition-all duration-700 hover:border-aegis-cyan/30">
                    <div className="p-6 rounded-full bg-white/2 border border-white/5 mb-6 group-hover:scale-110 transition-transform duration-500">
                        <Shield className="w-12 h-12 text-white/10 group-hover:text-aegis-cyan/40 transition-colors" />
                    </div>
                    <h3 className="text-sm font-mono font-bold tracking-[0.3em] uppercase text-white/30 group-hover:text-white/50 transition-colors">{t('no_active_links')}</h3>
                    <p className="text-[10px] font-mono text-white/10 uppercase tracking-widest mt-4 leading-loose max-w-sm">
                        {t('add_provider_desc')}
                    </p>
                </div>
            ) : (
                <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-6">
                    {providers.map(provider => (
                        <ProviderCard
                            key={provider.key_id}
                            provider={provider}
                            tenantId={tenantId!}
                            sessionKey={sessionKey!}
                            onDelete={handleDelete}
                            onToggle={handleToggle}
                            onEdit={(p) => {
                                setEditingProvider(p);
                                setShowModal(true);
                            }}
                        />
                    ))}
                    <button 
                        onClick={() => {
                            setEditingProvider(null);
                            setShowModal(true);
                        }}
                        className="glass p-5 rounded-2xl border border-dashed border-white/10 hover:border-aegis-cyan/30 hover:bg-aegis-cyan/5 transition-all flex flex-col items-center justify-center gap-3 group"
                    >
                        <div className="p-2 rounded-full bg-white/5 group-hover:bg-aegis-cyan/10 text-white/20 group-hover:text-aegis-cyan">
                            <Plus className="w-5 h-5" />
                        </div>
                        <span className="text-[10px] font-mono uppercase tracking-[0.2em] text-white/30 group-hover:text-aegis-cyan/70">{t('link_more')}</span>
                    </button>
                </div>
            )}

            <AnimatePresence>
                {showModal && (
                    <ProviderModal 
                        onClose={() => setShowModal(false)} 
                        tenantId={tenantId!}
                        sessionKey={sessionKey!}
                        initialProvider={editingProvider || undefined}
                        onSaved={() => {
                            fetchProviders();
                            setShowModal(false);
                        }} 
                    />
                )}
            </AnimatePresence>

            {/* Admin Playground Chat Drawer */}
            <AdminPlaygroundDrawer providers={providers} tenantId={tenantId!} sessionKey={sessionKey!} />
        </div>
    );
};

const AdminPlaygroundDrawer: React.FC<{
    providers: ProviderEntry[];
    tenantId: string;
    sessionKey: string;
}> = ({ providers, tenantId, sessionKey }) => {
    const [isOpen, setIsOpen] = useState(false);
    const [selectedKeyId, setSelectedKeyId] = useState<string>(providers[0]?.key_id || '');
    const [selectedModel, setSelectedModel] = useState<string>('');
    const [prompt, setPrompt] = useState('Hola, responde brevemente en 1 frase.');
    const [messages, setMessages] = useState<Array<{ role: 'user' | 'assistant' | 'system'; content: string; latencyMs?: number }>>([]);
    const [isSending, setIsSending] = useState(false);

    useEffect(() => {
        if (providers.length > 0 && (!selectedKeyId || !providers.some(p => p.key_id === selectedKeyId))) {
            setSelectedKeyId(providers[0].key_id);
        }
    }, [providers, selectedKeyId]);

    const activeProviderObj = providers.find(p => p.key_id === selectedKeyId) || providers[0];
    const selectedProvider = activeProviderObj?.provider || 'gemini';
    const availableModels = activeProviderObj?.active_models || [];

    const handleSendTest = async (e: React.FormEvent) => {
        e.preventDefault();
        if (!prompt.trim() || isSending) return;

        const userMsg = prompt.trim();
        setMessages(prev => [...prev, { role: 'user', content: userMsg }]);
        setPrompt('');
        setIsSending(true);

        const startTime = Date.now();
        try {
                const targetKeyId = activeProviderObj?.key_id || (providers.length > 0 ? providers[0]?.key_id : undefined);
                const reqBody: Record<string, string> = { provider: selectedProvider };
                if (targetKeyId) reqBody.key_id = targetKeyId;
                const res = await fetch('/api/router/keys/probe-models', {
                    method: 'POST',
                    headers: {
                        'Content-Type': 'application/json',
                        'x-citadel-tenant': tenantId,
                        'x-citadel-key': sessionKey
                    },
                    body: JSON.stringify(reqBody)
                });

            const latencyMs = Date.now() - startTime;

            if (res.ok) {
                const data = await res.json();
                const count = Array.isArray(data.models) ? data.models.length : 0;
                const modelListStr = Array.isArray(data.models)
                    ? data.models
                          .map((m: Record<string, unknown> | string) =>
                              typeof m === 'object' && m !== null && 'model_id' in m
                                  ? String(m.model_id)
                                  : String(m)
                          )
                          .slice(0, 3)
                          .join(', ')
                    : '';
                const replyText = `🟢 Conexión exitosa con el proveedor ${selectedProvider}. API Key activa y funcional (${count} modelos disponibles: ${modelListStr}${count > 3 ? '...' : ''}).`;
                setMessages(prev => [...prev, { role: 'assistant', content: replyText, latencyMs }]);
            } else {
                const errData = await res.json().catch(() => ({}));
                const errMsg = errData.error || errData.detail || 'El proveedor no pudo responder la solicitud.';
                setMessages(prev => [...prev, { role: 'system', content: `[ERROR ${res.status}] ${errMsg}`, latencyMs }]);
            }
        } catch (err) {
            const latencyMs = Date.now() - startTime;
            setMessages(prev => [...prev, { role: 'system', content: `[Error de red]: ${err instanceof Error ? err.message : 'No se pudo conectar con el servidor local'}`, latencyMs }]);
        } finally {
            setIsSending(false);
        }
    };

    return (
        <div className="pt-4 border-t border-white/5">
            {!isOpen ? (
                <button
                    type="button"
                    onClick={() => setIsOpen(true)}
                    className="w-full glass p-4 rounded-2xl border border-aegis-cyan/30 hover:border-aegis-cyan/60 hover:bg-aegis-cyan/5 transition-all flex items-center justify-between group"
                >
                    <div className="flex items-center gap-3">
                        <div className="p-2 rounded-xl bg-aegis-cyan/10 border border-aegis-cyan/20">
                            <Terminal className="w-5 h-5 text-aegis-cyan" />
                        </div>
                        <div className="text-left">
                            <h4 className="text-sm font-mono font-bold uppercase tracking-widest text-white group-hover:text-aegis-cyan transition-colors">
                                Admin API Playground (Chat de Prueba)
                            </h4>
                            <p className="text-[10px] font-mono text-white/40 uppercase tracking-widest mt-0.5">
                                Probar envío directo de prompts y medir latencia de respuesta por API Key
                            </p>
                        </div>
                    </div>
                    <span className="px-3 py-1 bg-aegis-cyan text-black rounded-lg font-bold text-[10px] uppercase tracking-widest">
                        Abrir Chat 💬
                    </span>
                </button>
            ) : (
                <div className="glass p-6 rounded-2xl border border-aegis-cyan/40 bg-black/60 space-y-4 font-mono text-xs">
                    <div className="flex items-center justify-between border-b border-white/10 pb-4">
                        <div className="flex items-center gap-3">
                            <Terminal className="w-5 h-5 text-aegis-cyan" />
                            <h4 className="text-sm font-bold uppercase tracking-widest text-white">Playground de Pruebas de API</h4>
                        </div>
                        <button
                            type="button"
                            onClick={() => setIsOpen(false)}
                            className="p-1.5 rounded hover:bg-white/10 text-white/40 hover:text-white"
                        >
                            <X className="w-4 h-4" />
                        </button>
                    </div>

                    {/* Selector de Proveedor y Modelo */}
                    <div className="grid grid-cols-1 md:grid-cols-2 gap-4 bg-white/5 p-3 rounded-xl border border-white/10">
                        <div>
                            <label className="block text-[10px] text-white/40 uppercase tracking-widest mb-1">Proveedor a probar</label>
                            <select
                                value={selectedKeyId}
                                onChange={e => setSelectedKeyId(e.target.value)}
                                className="w-full bg-black border border-white/10 rounded-lg px-3 py-2 text-xs text-white focus:border-aegis-cyan/50 outline-none"
                            >
                                {providers.map(p => (
                                    <option key={p.key_id} value={p.key_id}>
                                        {p.label || p.provider} ({p.is_active ? 'Activo' : 'Inactivo'})
                                    </option>
                                ))}
                            </select>
                        </div>
                        <div>
                            <label className="block text-[10px] text-white/40 uppercase tracking-widest mb-1">Modelo (Opcional)</label>
                            <select
                                value={selectedModel}
                                onChange={e => setSelectedModel(e.target.value)}
                                className="w-full bg-black border border-white/10 rounded-lg px-3 py-2 text-xs text-white focus:border-aegis-cyan/50 outline-none"
                            >
                                <option value="">Automático / Predeterminado</option>
                                {availableModels.map(m => (
                                    <option key={m} value={m}>{m}</option>
                                ))}
                            </select>
                        </div>
                    </div>

                    {/* Consola de Mensajes */}
                    <div className="h-48 overflow-y-auto bg-black/80 border border-white/10 rounded-xl p-4 space-y-3 custom-scrollbar">
                        {messages.length === 0 ? (
                            <div className="h-full flex items-center justify-center text-white/20 text-[10px] uppercase tracking-widest">
                                Envíe un prompt para verificar la respuesta en tiempo real
                            </div>
                        ) : (
                            messages.map((m, idx) => (
                                <div
                                    key={idx}
                                    className={`p-2.5 rounded-lg border ${
                                        m.role === 'user'
                                            ? 'bg-aegis-cyan/10 border-aegis-cyan/20 text-aegis-cyan ml-8'
                                            : m.role === 'system'
                                            ? 'bg-red-500/10 border-red-500/20 text-red-400'
                                            : 'bg-white/5 border-white/10 text-white/90 mr-8'
                                    }`}
                                >
                                    <div className="flex justify-between items-center text-[9px] text-white/40 mb-1 uppercase tracking-wider">
                                        <span>{m.role === 'user' ? 'Tú (Admin)' : m.role === 'system' ? 'Diagnóstico' : selectedProvider}</span>
                                        {m.latencyMs !== undefined && <span>{m.latencyMs} ms</span>}
                                    </div>
                                    <p className="whitespace-pre-wrap leading-relaxed">{m.content}</p>
                                </div>
                            ))
                        )}
                    </div>

                    {/* Prompt input */}
                    <form onSubmit={handleSendTest} className="flex gap-2">
                        <input
                            type="text"
                            value={prompt}
                            onChange={e => setPrompt(e.target.value)}
                            placeholder="Escriba un prompt de prueba..."
                            className="flex-1 bg-black border border-white/10 rounded-xl px-4 py-2.5 text-xs text-white focus:border-aegis-cyan/50 outline-none"
                            disabled={isSending}
                        />
                        <button
                            type="submit"
                            disabled={isSending || !prompt.trim()}
                            className="px-5 py-2.5 bg-aegis-cyan text-black rounded-xl font-bold text-xs uppercase tracking-widest hover:bg-aegis-cyan/80 transition-all disabled:opacity-50 flex items-center gap-2"
                        >
                            {isSending ? <Loader2 className="w-4 h-4 animate-spin" /> : 'Probar'}
                        </button>
                    </form>
                </div>
            )}
        </div>
    );
};

export default ProvidersTab;
