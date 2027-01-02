import React, { useState, useEffect, useCallback } from 'react';
import { Plus, Trash2, RefreshCw, Key, Info, Zap, Terminal, Eye, EyeOff, Loader2, Check, Search, X, Shield, Settings, Cloud, Download, Upload, CheckCircle, AlertCircle, ExternalLink } from 'lucide-react';
import { motion, AnimatePresence } from 'framer-motion';
import { useTranslation } from '../../i18n';
import { PROVIDER_PRESETS, PROVIDER_SHORT_LABELS, ProviderType } from '../../constants/enginePresets';
import { ProviderIcon } from './ProviderIcon';
import { isSafeHttpUrl } from '../../utils/safeUrl';

interface KeyInfo {
    key_id: string;
    provider: string;
    api_key: string;
    api_url?: string;
    label?: string;
    is_active: boolean;
    rate_limited_until?: string;
    active_models?: string[];
    is_free_tier?: boolean;
}

interface EncryptedKeysBackup {
    salt: string;
    nonce: string;
    ciphertext: string;
}

const ModelSelector: React.FC<{ 
    models: string[]; 
    selectedModels: string[]; 
    onChange: (selected: string[]) => void;
}> = ({ models, selectedModels, onChange }) => {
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
                <label className="text-[10px] font-mono text-white/40 uppercase tracking-widest">
                    Modelos Detectados ({selectedModels.length}/{models.length})
                </label>
                <div className="flex gap-3">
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
                    className="w-full bg-black/40 border border-white/10 rounded-xl py-2.5 px-4 pl-10 text-[11px] font-mono focus:border-aegis-cyan/50 placeholder:text-white/10 outline-none text-white"
                />
                <Search className="absolute left-3.5 top-1/2 -translate-y-1/2 w-3.5 h-3.5 text-white/20" />
            </div>

            <div className="max-h-40 overflow-y-auto space-y-1 pr-2 custom-scrollbar">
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
                        <span className="text-[11px] font-mono text-white/60 group-hover:text-white transition-colors truncate">
                            {model}
                        </span>
                    </label>
                ))}
            </div>
        </div>
    );
};

const KeyModal: React.FC<{
    onClose: () => void;
    onSaved: () => void;
    tenantId: string;
    sessionKey: string;
    initialKey?: KeyInfo;
}> = ({ onClose, onSaved, tenantId, sessionKey, initialKey }) => {
    const isEdit = !!initialKey;
    const { t } = useTranslation();
    const isKeylessProvider = (p: ProviderType) => p === 'ollama' || p === 'custom';
    const [selectedProvider, setSelectedProvider] = useState<ProviderType>(
        (initialKey?.provider as ProviderType) || 'openai'
    );
    const [apiKey, setApiKey] = useState('');
    const [label, setLabel] = useState(initialKey?.label || '');
    const [showKey, setShowKey] = useState(false);
    const [isVerifying, setIsVerifying] = useState(false);
    const [isSaving, setIsSaving] = useState(false);
    const [models, setModels] = useState<string[]>([]);
    const [selectedModels, setSelectedModels] = useState<string[]>(initialKey?.active_models || []);
    const [isFreeTier, setIsFreeTier] = useState<boolean>(initialKey?.is_free_tier ?? false);
    const [isActive, setIsActive] = useState<boolean>(initialKey?.is_active ?? true);
    const [verifyError, setVerifyError] = useState<string | null>(null);
    const [step, setStep] = useState<'config' | 'models'>(isEdit ? 'models' : 'config');

    const handleVerify = useCallback(async () => {
        setIsVerifying(true);
        setVerifyError(null);
        try {
            const res = await fetch('/api/providers/models', {
                method: 'POST',
                headers: { 
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey
                },
                body: JSON.stringify({
                    provider: selectedProvider,
                    ...(isKeylessProvider(selectedProvider) ? {} : { api_key: apiKey || '' }),
                    api_url: PROVIDER_PRESETS[selectedProvider].url
                })
            });
            if (res.ok) {
                const data = await res.json();
                const models = Array.isArray(data.models) ? data.models : [];
                setModels(models);
                if (!isEdit) setSelectedModels(models);
                setStep('models');
                if (models.length === 0) {
                    setVerifyError(t('no_models_returned'));
                }
            } else {
                let errMessage = '';
                try {
                    const errData = await res.json();
                    errMessage = errData.error || errData.detail || '';
                } catch { /* silencio */ }
                const prefix = res.status === 502 ? `${t('provider_rejected_key')}: ` : '';
                setVerifyError(prefix + (errMessage || t('invalid_api_key_error')));
            }
        } catch (err) {
            setVerifyError(t('provider_connection_error'));
        } finally {
            setIsVerifying(false);
        }
    }, [apiKey, isEdit, selectedProvider, sessionKey, tenantId, t]);

    useEffect(() => {
        if (isEdit && models.length === 0) {
            handleVerify();
        }
    }, [isEdit, models.length, handleVerify]);

    const handleSave = async () => {
        setIsSaving(true);
        try {
            const url = isEdit
                ? `/api/router/keys/tenant/${encodeURIComponent(initialKey.key_id)}?tenant_id=${encodeURIComponent(tenantId)}`
                : '/api/router/keys/tenant';
            
            const res = await fetch(url, {
                method: isEdit ? 'PUT' : 'POST',
                headers: { 
                    'Content-Type': 'application/json',
                    'x-citadel-key': sessionKey
                },
                body: JSON.stringify({
                    tenant_id: tenantId,
                    provider: selectedProvider,
                    ...(apiKey.trim() ? { api_key: apiKey.trim() } : {}),
                    api_url: PROVIDER_PRESETS[selectedProvider].url,
                    models: selectedModels,
                    is_free_tier: isFreeTier,
                    is_active: isActive,
                    label: label || null,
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
            className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/80 backdrop-blur-md"
        >
            <div className="bg-[#0c121b] w-full max-w-2xl rounded-3xl border border-white/15 shadow-[0_24px_80px_rgba(0,0,0,0.9)] overflow-hidden relative max-h-[90vh] overflow-y-auto">
                <button 
                    onClick={onClose}
                    className="absolute top-6 right-6 p-2 rounded-full hover:bg-white/5 text-white/30 hover:text-white transition-colors"
                >
                    <X className="w-5 h-5" />
                </button>

                <div className="p-8">
                    <div className="flex items-center gap-4 mb-6">
                        <div className="p-3 rounded-2xl bg-aegis-cyan/10 border border-aegis-cyan/20">
                            {isEdit ? <Settings className="w-6 h-6 text-aegis-cyan" /> : <Plus className="w-6 h-6 text-aegis-cyan" />}
                        </div>
                        <div>
                            <h2 className="text-xl font-bold tracking-[0.2em] uppercase text-white">
                                {isEdit ? 'Editar Clave' : 'Vincular Clave'}
                            </h2>
                            <p className="text-[10px] font-mono text-white/30 uppercase tracking-widest mt-1">
                                {isEdit ? initialKey.label || selectedProvider : 'Llave cognitiva del tenant'}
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
                                className="space-y-6"
                            >
                                <div className="grid grid-cols-3 sm:grid-cols-5 gap-2">
                                    {(Object.keys(PROVIDER_PRESETS) as ProviderType[]).map((key) => {
                                        const preset = PROVIDER_PRESETS[key];
                                        const isSelected = selectedProvider === key;
                                        return (
                                            <button 
                                                key={key} 
                                                disabled={isEdit}
                                                type="button"
                                                onClick={() => {
                                                    setSelectedProvider(key);
                                                    setVerifyError(null);
                                                }} 
                                                className={`p-2.5 rounded-xl border transition-all duration-200 flex flex-col items-center gap-1.5 group ${isSelected ? 'bg-aegis-cyan/20 border-aegis-cyan shadow-[0_0_15px_rgba(0,186,211,0.2)] text-white' : 'bg-white/5 border-white/10 hover:border-white/30 hover:bg-white/10 text-white/65 hover:text-white'} ${isEdit && !isSelected ? 'hidden' : ''}`}
                                                title={preset.label}
                                            >
                                                <ProviderIcon provider={key} className="w-4 h-4" />
                                                <span className="text-[10px] font-mono leading-tight truncate max-w-full">
                                                    {PROVIDER_SHORT_LABELS[key] ?? preset.label}
                                                </span>
                                            </button>
                                        );
                                    })}
                                </div>

                                <div className="space-y-4">
                                    {!isKeylessProvider(selectedProvider) && (
                                        <div className="space-y-1.5">
                                            <div className="flex justify-between items-center ml-1 gap-2">
                                                <label className="text-[10px] font-mono text-white/40 uppercase tracking-widest">API Key de {PROVIDER_PRESETS[selectedProvider].label}</label>
                                                {PROVIDER_PRESETS[selectedProvider].keyLink && (
                                                    <a
                                                        href={PROVIDER_PRESETS[selectedProvider].keyLink}
                                                        target="_blank"
                                                        rel="noopener noreferrer"
                                                        className="inline-flex items-center gap-1 px-2 py-0.5 rounded-lg border border-aegis-cyan/30 bg-aegis-cyan/10 text-[10px] font-mono text-aegis-cyan hover:bg-aegis-cyan/20 transition-colors shrink-0"
                                                    >
                                                        Conseguir API Key
                                                        <ExternalLink className="w-3 h-3" />
                                                    </a>
                                                )}
                                            </div>
                                            <div className="relative">
                                                <input
                                                    type={showKey ? 'text' : 'password'}
                                                    value={apiKey}
                                                    onChange={(e) => setApiKey(e.target.value)}
                                                    placeholder={isEdit ? "••••••••••••••••" : "sk-..."}
                                                    className="w-full bg-black/40 border border-white/10 rounded-xl py-2.5 px-4 pr-10 text-xs font-mono focus:border-aegis-cyan/50 outline-none text-white"
                                                />
                                                <button
                                                    type="button"
                                                    onClick={() => setShowKey(!showKey)}
                                                    className="absolute right-3 top-1/2 -translate-y-1/2 text-white/20 hover:text-white/50 transition-colors"
                                                >
                                                    {showKey ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
                                                </button>
                                            </div>
                                        </div>
                                    )}

                                    <div className="space-y-1.5">
                                        <label className="block text-[10px] font-mono text-white/40 uppercase tracking-widest ml-1">Identificador de la Clave</label>
                                        <input
                                            type="text"
                                            value={label}
                                            onChange={(e) => setLabel(e.target.value)}
                                            placeholder="Mi llave personal"
                                            className="w-full bg-black/40 border border-white/10 rounded-xl py-2.5 px-4 text-xs font-mono focus:border-aegis-cyan/50 outline-none text-white"
                                        />
                                    </div>

                                    {verifyError && (
                                        <div className="bg-red-500/10 border border-red-500/30 p-3 rounded-xl flex items-center gap-3">
                                            <Terminal className="w-4 h-4 text-red-500" />
                                            <p className="text-[10px] font-mono text-red-400 uppercase tracking-tight">{verifyError}</p>
                                        </div>
                                    )}

                                    <button
                                        type="button"
                                        onClick={handleVerify}
                                        disabled={isVerifying || (!apiKey && !isEdit && !isKeylessProvider(selectedProvider))}
                                        className={`w-full group relative overflow-hidden rounded-xl py-3.5 transition-all duration-500 ${isVerifying ? "bg-aegis-cyan/20 cursor-wait" : "bg-aegis-cyan/10 hover:bg-aegis-cyan/20 border border-aegis-cyan/30"}`}
                                    >
                                        <div className="relative z-10 flex items-center justify-center gap-3">
                                            {isVerifying ? <Loader2 className="w-4 h-4 text-aegis-cyan animate-spin" /> : <Shield className="w-4 h-4 text-aegis-cyan" />}
                                            <span className="text-[10px] font-mono font-bold tracking-[0.3em] uppercase text-aegis-cyan">
                                                {isVerifying ? 'Verificando...' : 'Verificar y ver modelos'}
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
                                className="space-y-4"
                            >
                                <ModelSelector models={models} selectedModels={selectedModels} onChange={setSelectedModels} />

                                <div className="space-y-3">
                                    {/* Active state toggle */}
                                    <button
                                        type="button"
                                        onClick={() => setIsActive(v => !v)}
                                        className={`w-full flex items-center justify-between px-4 py-3 rounded-xl border transition-all ${isActive ? 'bg-green-500/10 border-green-500/30' : 'bg-white/5 border-white/10 hover:border-white/20'}`}
                                    >
                                        <div className="text-left">
                                            <p className={`text-[10px] font-mono font-bold uppercase tracking-widest ${isActive ? 'text-green-400' : 'text-white/40'}`}>
                                                {isActive ? 'Llave Activa' : 'Llave Inactiva'}
                                            </p>
                                            <p className="text-[8px] font-mono text-white/20 mt-0.5 uppercase">
                                                {isActive ? 'Disponible para enrutamiento' : 'Desactivada para enrutamiento'}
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
                                                {isFreeTier ? 'Clave de nivel Gratuito' : 'Clave de nivel Pago'}
                                            </p>
                                            <p className="text-[8px] font-mono text-white/20 mt-0.5 uppercase">
                                                {isFreeTier ? 'Se consume primero' : 'Consumo secundario'}
                                            </p>
                                        </div>
                                        <div className={`w-10 h-5 rounded-full transition-all relative ${isFreeTier ? 'bg-emerald-500/40' : 'bg-white/10'}`}>
                                            <div className={`absolute top-0.5 w-4 h-4 rounded-full transition-all ${isFreeTier ? 'left-5 bg-emerald-400' : 'left-0.5 bg-white/30'}`} />
                                        </div>
                                    </button>
                                </div>

                                <div className="flex gap-4 pt-4 border-t border-white/10">
                                    <button 
                                        type="button"
                                        onClick={() => setStep('config')}
                                        disabled={isSaving}
                                        className="flex-1 px-4 py-2.5 border border-white/10 rounded-xl text-[10px] font-mono text-white/40 hover:bg-white/5 transition-colors uppercase tracking-widest"
                                    >
                                        ← {isEdit ? 'Editar Key' : 'Atrás'}
                                    </button>
                                    <button 
                                        type="button"
                                        onClick={handleSave}
                                        disabled={isSaving || selectedModels.length === 0}
                                        className="flex-[2] px-8 py-2.5 bg-aegis-cyan/20 border border-aegis-cyan/30 rounded-xl text-[10px] font-mono text-aegis-cyan hover:bg-aegis-cyan/30 transition-colors uppercase tracking-widest font-bold flex items-center justify-center gap-2"
                                    >
                                        {isSaving ? <Loader2 className="w-3 h-3 animate-spin" /> : <Check className="w-3 h-3" />}
                                        {isSaving ? 'Guardando...' : isEdit ? 'Actualizar Clave' : 'Activar Clave'}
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

const TenantKeyManager: React.FC<{ tenantId: string; sessionKey: string; initialTab?: 'keys' | 'connect' }> = ({ tenantId, sessionKey, initialTab = 'keys' }) => {
    const { t } = useTranslation();
    const [keys, setKeys] = useState<KeyInfo[]>([]);
    const [isLoading, setIsLoading] = useState(false);
    const [showModal, setShowModal] = useState(false);
    const [editingKey, setEditingKey] = useState<KeyInfo | null>(null);
    // Key Health Verification State
    const [keyHealthState, setKeyHealthState] = useState<Record<string, { status: 'testing' | 'valid' | 'invalid'; error?: string; count?: number }>>({});

    const handleTestKeyHealth = async (key: KeyInfo) => {
        setKeyHealthState(prev => ({ ...prev, [key.key_id]: { status: 'testing' } }));
        try {
            const providerKey = (key.provider as ProviderType) || 'openai';
            const presetUrl = PROVIDER_PRESETS[providerKey]?.url;
            const res = await fetch('/api/router/keys/probe-models', {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey
                },
                body: JSON.stringify({
                    provider: key.provider,
                    key_id: key.key_id,
                    api_key: key.api_key || undefined,
                    api_url: key.api_url || presetUrl
                })
            });

            if (res.ok) {
                const data = await res.json();
                const count = Array.isArray(data.models) ? data.models.length : 0;
                setKeyHealthState(prev => ({ ...prev, [key.key_id]: { status: 'valid', count } }));
            } else {
                let errText = 'Clave rechazada por la API';
                try {
                    const errJson = await res.json();
                    errText = errJson.detail || errJson.error || errText;
                } catch {
                    // Ignore JSON parse failure on non-JSON error response
                }
                setKeyHealthState(prev => ({ ...prev, [key.key_id]: { status: 'invalid', error: errText } }));
            }
        } catch (err) {
            setKeyHealthState(prev => ({ ...prev, [key.key_id]: { status: 'invalid', error: 'Error de red al verificar clave' } }));
        }
    };

    // Aegis Connect state
    const [activeTab, setActiveTab] = useState<'keys' | 'connect'>(initialTab);
    const [orionToken, setOrionToken] = useState('');
    const [orionStatus, setOrionStatus] = useState<string | null>(null);
    const [tunnelUrl, setTunnelUrl] = useState<string | null>(null);
    const [isSavingOrion, setIsSavingOrion] = useState(false);
    const [orionError, setOrionError] = useState<string | null>(null);
    const [orionSuccess, setOrionSuccess] = useState(false);

    const fetchKeys = useCallback(async () => {
        setIsLoading(true);
        try {
            const res = await fetch(
                `/api/router/keys/tenant?tenant_id=${encodeURIComponent(tenantId)}`,
                { headers: { 'x-citadel-key': sessionKey } }
            );
            if (res.ok) {
                const data = await res.json();
                setKeys(data.keys || []);
            }
        } catch (err) {
            console.error('Failed to fetch tenant keys:', err);
        } finally {
            setIsLoading(false);
        }
    }, [tenantId, sessionKey]);

    const fetchConnectStatus = useCallback(async () => {
        try {
            const configRes = await fetch('/api/workspace/config', {
                headers: { 
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey
                }
            });
            if (configRes.ok) {
                const configData = await configRes.json();
                setOrionStatus(configData.orion_id_token_status || null);
            }

            const statusRes = await fetch('/api/system/connection-info', {
                headers: {
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey
                }
            });
            if (statusRes.ok) {
                const statusData = await statusRes.json();
                setTunnelUrl(
                    statusData.tunnel_status === 'active' && statusData.tunnel_url ? statusData.tunnel_url : null
                );
            }
        } catch (err) {
            console.error('Error fetching Aegis Connect status:', err);
        }
    }, [tenantId, sessionKey]);

    useEffect(() => { 
        fetchKeys(); 
        fetchConnectStatus();
    }, [fetchKeys, fetchConnectStatus]);

    const [passwordPromptType, setPasswordPromptType] = useState<'export' | 'import' | null>(null);
    const [promptPassword, setPromptPassword] = useState('');
    const [importFileContent, setImportFileContent] = useState<EncryptedKeysBackup | null>(null);
    const [modalError, setModalError] = useState<string | null>(null);
    const [isProcessingBackup, setIsProcessingBackup] = useState(false);

    const initiateExport = () => {
        setPromptPassword('');
        setModalError(null);
        setPasswordPromptType('export');
    };

    const initiateImport = () => {
        const fileInput = document.getElementById('import-keys-file');
        if (fileInput) {
            fileInput.click();
        }
    };

    const handleFileSelect = (e: React.ChangeEvent<HTMLInputElement>) => {
        const file = e.target.files?.[0];
        if (!file) return;

        const reader = new FileReader();
        reader.onload = (event) => {
            try {
                const json = JSON.parse(event.target?.result as string);
                if (!json.salt || !json.nonce || !json.ciphertext) {
                    alert('Archivo de backup inválido. Debe contener salt, nonce y ciphertext.');
                    return;
                }
                setImportFileContent(json);
                setPromptPassword('');
                setModalError(null);
                setPasswordPromptType('import');
            } catch (err) {
                alert('Error al leer el archivo: no es un JSON válido.');
            }
        };
        reader.readAsText(file);
        e.target.value = '';
    };

    const handleExportConfirm = async (e: React.FormEvent) => {
        e.preventDefault();
        if (!promptPassword.trim()) {
            setModalError('Se requiere una contraseña para encriptar el backup.');
            return;
        }
        setIsProcessingBackup(true);
        setModalError(null);
        try {
            const res = await fetch('/api/router/keys/export', {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey
                },
                body: JSON.stringify({ password: promptPassword })
            });

            if (res.ok) {
                const data = await res.json();
                const blob = new Blob([JSON.stringify(data, null, 2)], { type: 'application/json' });
                const url = URL.createObjectURL(blob);
                const a = document.createElement('a');
                a.href = url;
                a.download = `aegis_keys_tenant_${tenantId}_${Date.now()}.aegiskey`;
                a.click();
                URL.revokeObjectURL(url);
                setPasswordPromptType(null);
            } else {
                const d = await res.json();
                setModalError(d.detail || 'Falló la exportación de llaves.');
            }
        } catch (err) {
            setModalError(err instanceof Error ? err.message : 'Error desconocido.');
        } finally {
            setIsProcessingBackup(false);
        }
    };

    const handleImportConfirm = async (e: React.FormEvent) => {
        e.preventDefault();
        if (!promptPassword.trim()) {
            setModalError('Ingrese la contraseña de descifrado.');
            return;
        }
        if (!importFileContent) {
            setModalError('No se encontró el contenido del archivo de importación.');
            return;
        }
        setIsProcessingBackup(true);
        setModalError(null);
        try {
            const res = await fetch('/api/router/keys/import', {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey
                },
                body: JSON.stringify({
                    password: promptPassword,
                    salt: importFileContent.salt,
                    nonce: importFileContent.nonce,
                    ciphertext: importFileContent.ciphertext
                })
            });

            if (res.ok) {
                const data = await res.json();
                alert(`Importación exitosa: se restauraron ${data.count} llaves.`);
                setPasswordPromptType(null);
                await fetchKeys();
            } else {
                const d = await res.json();
                setModalError(d.detail || 'Contraseña incorrecta o backup corrupto.');
            }
        } catch (err) {
            setModalError(err instanceof Error ? err.message : 'Error desconocido.');
        } finally {
            setIsProcessingBackup(false);
        }
    };

    const handleToggle = async (keyId: string, newActive: boolean) => {
        setKeys(prev => prev.map(k =>
            k.key_id === keyId ? { ...k, is_active: newActive } : k
        ));
        try {
            const res = await fetch(`/api/router/keys/tenant/${encodeURIComponent(keyId)}?tenant_id=${encodeURIComponent(tenantId)}`, {
                method: 'PUT',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-key': sessionKey,
                },
                body: JSON.stringify({ is_active: newActive }),
            });
            if (!res.ok) {
                setKeys(prev => prev.map(k =>
                    k.key_id === keyId ? { ...k, is_active: !newActive } : k
                ));
            }
        } catch {
            setKeys(prev => prev.map(k =>
                k.key_id === keyId ? { ...k, is_active: !newActive } : k
            ));
        }
    };

    const handleToggleFreeTier = async (keyId: string, nextFree: boolean) => {
        setKeys(prev => prev.map(k =>
            k.key_id === keyId ? { ...k, is_free_tier: nextFree } : k
        ));
        try {
            const res = await fetch(`/api/router/keys/tenant/${encodeURIComponent(keyId)}?tenant_id=${encodeURIComponent(tenantId)}`, {
                method: 'PUT',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-key': sessionKey,
                },
                body: JSON.stringify({ is_free_tier: nextFree }),
            });
            if (!res.ok) {
                await fetchKeys();
            }
        } catch {
            await fetchKeys();
        }
    };

    const handleDelete = async (keyId: string) => {
        if (!confirm('¿Eliminar esta clave personal?')) return;
        try {
            await fetch(
                `/api/router/keys/tenant/${encodeURIComponent(keyId)}?tenant_id=${encodeURIComponent(tenantId)}`,
                { 
                    method: 'DELETE',
                    headers: { 'x-citadel-key': sessionKey }
                }
            );
            await fetchKeys();
        } catch (err) {
            console.error('Failed to delete key:', err);
        }
    };

    const handleSaveOrionToken = async (e: React.FormEvent) => {
        e.preventDefault();
        setIsSavingOrion(true);
        setOrionError(null);
        setOrionSuccess(false);

        if (orionToken.trim() && !orionToken.trim().startsWith('orion_id_tok_live_aegis_')) {
            setOrionError('Token inválido. Debe comenzar con orion_id_tok_live_aegis_');
            setIsSavingOrion(false);
            return;
        }

        try {
            const res = await fetch('/api/workspace/config', {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey
                },
                body: JSON.stringify({
                    key: 'orion_id_token',
                    value: orionToken.trim()
                })
            });

            if (res.ok) {
                setOrionSuccess(true);
                setOrionToken('');
                setTimeout(() => setOrionSuccess(false), 3000);
                await fetchConnectStatus();
            } else {
                const errData = await res.json();
                setOrionError(errData.error || 'Error al guardar el token');
            }
        } catch (err) {
            setOrionError('Error al conectar con la API');
        } finally {
            setIsSavingOrion(false);
        }
    };

    const handleDisconnectOrion = async () => {
        if (!confirm('¿Desconectar este nodo de Orion ID? El túnel público se desactivará.')) return;
        setIsSavingOrion(true);
        setOrionError(null);

        try {
            const res = await fetch('/api/workspace/config', {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey
                },
                body: JSON.stringify({
                    key: 'orion_id_token',
                    value: ''
                })
            });

            if (res.ok) {
                await fetchConnectStatus();
            } else {
                setOrionError('Error al desconectar');
            }
        } catch (err) {
            setOrionError('Error de red');
        } finally {
            setIsSavingOrion(false);
        }
    };

    const getRateLimitText = (until: string | undefined): string => {
        if (!until) return '';
        const ms = new Date(until).getTime() - Date.now();
        if (ms <= 0) return '';
        const minutes = Math.ceil(ms / 60000);
        return t('rate_limited_until', { minutes: minutes.toString() });
    };

    return (
        <div className="glass p-6 rounded-2xl border border-white/10 bg-white/[0.01]">
            {/* Tab Navigation */}
            <div className="flex gap-4 border-b border-white/10 pb-4 mb-6">
                <button
                    type="button"
                    onClick={() => setActiveTab('keys')}
                    className={`pb-2 px-1 text-xs font-mono font-bold tracking-widest uppercase transition-all relative ${
                        activeTab === 'keys' ? 'text-aegis-cyan' : 'text-white/40 hover:text-white'
                    }`}
                >
                    {t('my_keys')}
                    {activeTab === 'keys' && (
                        <motion.div layoutId="activeTabUnderline" className="absolute bottom-0 left-0 right-0 h-0.5 bg-aegis-cyan" />
                    )}
                </button>
                <button
                    type="button"
                    onClick={() => setActiveTab('connect')}
                    className={`pb-2 px-1 text-xs font-mono font-bold tracking-widest uppercase transition-all relative flex items-center gap-2 ${
                        activeTab === 'connect' ? 'text-aegis-cyan' : 'text-white/40 hover:text-white'
                    }`}
                >
                    <Cloud className="w-3.5 h-3.5" />
                    Aegis Connect
                    {orionStatus === 'configured' && (
                        <span
                            className={`w-1.5 h-1.5 rounded-full animate-pulse ${tunnelUrl ? 'bg-green-500' : 'bg-amber-400'}`}
                            title={tunnelUrl ? 'Túnel activo' : 'Token guardado · sin conexión al relay'}
                        />
                    )}
                    {activeTab === 'connect' && (
                        <motion.div layoutId="activeTabUnderline" className="absolute bottom-0 left-0 right-0 h-0.5 bg-aegis-cyan" />
                    )}
                </button>
            </div>

            <AnimatePresence mode="wait">
                {activeTab === 'keys' ? (
                    <motion.div
                        key="keysTab"
                        initial={{ opacity: 0, y: 10 }}
                        animate={{ opacity: 1, y: 0 }}
                        exit={{ opacity: 0, y: -10 }}
                        className="space-y-6"
                    >
                        <div className="flex items-start gap-3 p-3 bg-white/5 border border-white/10 rounded-lg">
                            <Info className="w-4 h-4 text-aegis-cyan mt-0.5 shrink-0" />
                            <p className="text-[10px] font-mono text-white/40 leading-relaxed uppercase tracking-wider">
                                {t('global_keys_usage_info')}
                            </p>
                        </div>

                        <div className="flex items-center justify-between">
                            <div className="flex items-center gap-3">
                                <Key className="w-5 h-5 text-aegis-cyan" />
                                <h3 className="text-sm font-mono font-bold tracking-widest uppercase text-white">{t('my_keys')}</h3>
                            </div>
                            <div className="flex gap-2">
                                <button type="button" onClick={fetchKeys} className="p-2 border border-white/10 rounded-lg hover:bg-white/5 transition-colors">
                                    <RefreshCw className={`w-4 h-4 text-white/40 ${isLoading ? 'animate-spin' : ''}`} />
                                </button>
                                <button
                                    type="button"
                                    onClick={initiateExport}
                                    className="flex items-center gap-2 px-3 py-2 border border-white/10 rounded-lg hover:bg-white/5 transition-colors text-xs font-mono text-white/60"
                                    title="Exportar llaves (encriptadas)"
                                >
                                    <Download className="w-4 h-4" /> Exportar
                                </button>
                                <button
                                    type="button"
                                    onClick={initiateImport}
                                    className="flex items-center gap-2 px-3 py-2 border border-white/10 rounded-lg hover:bg-white/5 transition-colors text-xs font-mono text-white/60"
                                    title="Importar llaves (encriptadas)"
                                >
                                    <Upload className="w-4 h-4" /> Importar
                                </button>
                                <button
                                    type="button"
                                    onClick={() => { setEditingKey(null); setShowModal(true); }}
                                    className="flex items-center gap-2 px-3 py-2 bg-aegis-cyan/10 border border-aegis-cyan/30 rounded-lg hover:bg-aegis-cyan/20 transition-colors text-xs font-mono text-aegis-cyan font-bold"
                                >
                                    <Plus className="w-4 h-4" /> {t('add_key')}
                                </button>
                                <input
                                    type="file"
                                    id="import-keys-file"
                                    className="hidden"
                                    accept=".aegiskey"
                                    onChange={handleFileSelect}
                                />
                            </div>
                        </div>

                        {isLoading && keys.length === 0 ? (
                            <div className="text-center py-8 text-white/30 text-xs font-mono uppercase tracking-widest animate-pulse">{t('syncing')}</div>
                        ) : keys.length === 0 ? (
                            <div className="text-center py-8 text-white/30 text-xs font-mono uppercase tracking-widest border border-dashed border-white/10 rounded-xl bg-white/2">{t('personal_keys_notice')}</div>
                        ) : (
                            <div className="overflow-x-auto">
                                <table className="w-full text-xs font-mono">
                                    <thead>
                                        <tr className="text-white/30 uppercase tracking-widest border-b border-white/5">
                                            <th className="text-left py-2 pr-3">Identificador</th>
                                            <th className="text-left py-2 pr-3">Proveedor</th>
                                            <th className="text-left py-2 pr-3">Clasificación</th>
                                            <th className="text-left py-2 pr-3">Modelos Habilitados</th>
                                            <th className="text-left py-2 pr-3">Salud API</th>
                                            <th className="text-left py-2 pr-3">Estado</th>
                                            <th className="text-right py-2 pl-3 sticky right-0 bg-[#0b0f17]/95 backdrop-blur">Acciones</th>
                                        </tr>
                                    </thead>
                                    <tbody>
                                        {keys.map((k) => {
                                            const rateLimitText = getRateLimitText(k.rate_limited_until);
                                            const health = keyHealthState[k.key_id];
                                            return (
                                                <tr key={k.key_id} className="border-b border-white/5 hover:bg-white/[0.02]">
                                                    <td className="py-3 pr-3 text-white font-bold">{k.label || '—'}</td>
                                                    <td className="py-3 pr-3 text-aegis-cyan uppercase">{k.provider}</td>
                                                    <td className="py-3 pr-3">
                                                        <button
                                                            type="button"
                                                            onClick={() => void handleToggleFreeTier(k.key_id, !k.is_free_tier)}
                                                            title="Click para cambiar entre FREE y PAID"
                                                            className={`px-2 py-0.5 rounded text-[9px] font-bold border uppercase transition-opacity hover:opacity-80 ${k.is_free_tier ? 'text-emerald-400 border-emerald-500/30 bg-emerald-500/10' : 'text-purple-400 border-purple-500/30 bg-purple-500/10'}`}
                                                        >
                                                            {k.is_free_tier ? 'FREE' : 'PAID'}
                                                        </button>
                                                    </td>
                                                    <td className="py-3 pr-3 text-white/40 truncate max-w-[160px]" title={k.active_models?.join(', ')}>
                                                        {k.active_models && k.active_models.length > 0 ? (
                                                            <>
                                                                {k.active_models.slice(0, 2).join(', ')}
                                                                {k.active_models.length > 2 && ` (+${k.active_models.length - 2})`}
                                                            </>
                                                        ) : 'Auto'}
                                                    </td>
                                                    <td className="py-3 pr-4">
                                                        {health?.status === 'testing' ? (
                                                            <span className="flex items-center gap-1.5 text-[9px] text-aegis-cyan animate-pulse font-bold">
                                                                <Loader2 className="w-3 h-3 animate-spin" /> Verificando...
                                                            </span>
                                                        ) : health?.status === 'valid' ? (
                                                            <span className="flex items-center gap-1 text-[9px] text-emerald-400 font-bold bg-emerald-500/10 border border-emerald-500/30 px-2 py-0.5 rounded" title={`${health.count} modelos activos`}>
                                                                <CheckCircle className="w-3 h-3" /> Funciona ({health.count})
                                                            </span>
                                                        ) : health?.status === 'invalid' ? (
                                                            <span className="flex items-center gap-1 text-[9px] text-red-400 font-bold bg-red-500/10 border border-red-500/30 px-2 py-0.5 rounded truncate max-w-[140px]" title={health.error}>
                                                                <AlertCircle className="w-3 h-3 shrink-0" /> Error
                                                            </span>
                                                        ) : (
                                                            <span className="text-[9px] text-white/30 uppercase">Sin probar</span>
                                                        )}
                                                    </td>
                                                    <td className="py-3 pr-4">
                                                        {rateLimitText ? (
                                                            <span className="text-yellow-400 uppercase">{rateLimitText}</span>
                                                        ) : (
                                                            <button
                                                                type="button"
                                                                onClick={() => handleToggle(k.key_id, !k.is_active)}
                                                                className={`relative w-10 h-5 rounded-full transition-colors duration-300
                                                                    ${k.is_active ? 'bg-green-500/40 border-green-500/50' : 'bg-white/10 border-white/20'}
                                                                    border hover:opacity-80`}
                                                                title={k.is_active ? 'Activo' : 'Inactivo'}
                                                            >
                                                                <div className={`absolute top-0.5 w-4 h-4 rounded-full transition-all duration-300
                                                                    ${k.is_active ? 'left-5 bg-green-400' : 'left-0.5 bg-white/30'}`}
                                                                />
                                                            </button>
                                                        )}
                                                    </td>
                                                    <td className="py-3 pl-3 text-right sticky right-0 bg-[#0b0f17]/95 backdrop-blur">
                                                        <div className="flex items-center justify-end gap-1.5">
                                                            <button
                                                                type="button"
                                                                onClick={() => handleTestKeyHealth(k)}
                                                                className="p-1.5 border border-aegis-cyan/30 rounded bg-aegis-cyan/10 hover:bg-aegis-cyan/20 transition-colors group"
                                                                title="Probar si la clave funciona"
                                                            >
                                                                <Zap className="w-3.5 h-3.5 text-aegis-cyan group-hover:scale-110 transition-transform" />
                                                            </button>
                                                            <button
                                                                type="button"
                                                                onClick={() => { setEditingKey(k); setShowModal(true); }}
                                                                className="p-1.5 border border-white/10 rounded hover:bg-white/5 transition-colors group"
                                                                title="Editar modelos/clave"
                                                            >
                                                                <Settings className="w-3.5 h-3.5 text-white/30 group-hover:text-white" />
                                                            </button>
                                                            <button
                                                                type="button"
                                                                onClick={() => handleDelete(k.key_id)}
                                                                className="p-1.5 border border-red-500/20 rounded hover:bg-red-500/10 transition-colors group"
                                                                title="Eliminar"
                                                            >
                                                                <Trash2 className="w-3.5 h-3.5 text-red-400 group-hover:text-red-500" />
                                                            </button>
                                                        </div>
                                                    </td>
                                                </tr>
                                            );
                                        })}
                                    </tbody>
                                </table>
                            </div>
                        )}
                    </motion.div>
                ) : (
                    <motion.div
                        key="connectTab"
                        initial={{ opacity: 0, y: 10 }}
                        animate={{ opacity: 1, y: 0 }}
                        exit={{ opacity: 0, y: -10 }}
                        className="space-y-6"
                    >
                        <div className="flex items-start gap-3 p-3 bg-white/5 border border-white/10 rounded-lg">
                            <Cloud className="w-4 h-4 text-aegis-cyan mt-0.5 shrink-0 animate-pulse" />
                            <div>
                                <p className="text-[10px] font-mono text-white/80 leading-relaxed uppercase tracking-wider font-bold">
                                    Vincular con Orion ID
                                </p>
                                <p className="text-[9px] font-mono text-white/40 leading-relaxed uppercase tracking-widest mt-1">
                                    Conectá tu nodo de Aegis para habilitar un túnel HTTPS persistente. Vas a poder acceder de forma remota a tu terminal a través de tu slug de Orion ID.
                                </p>
                            </div>
                        </div>

                        {orionStatus === 'configured' ? (
                            <div className={`p-6 rounded-2xl border space-y-4 ${tunnelUrl ? 'border-emerald-500/20 bg-emerald-500/[0.02]' : 'border-amber-500/30 bg-amber-500/[0.03]'}`}>
                                <div className="flex items-center justify-between gap-2">
                                    <div className="flex items-center gap-3">
                                        <span className="relative flex h-3 w-3">
                                            <span className={`animate-ping absolute inline-flex h-full w-full rounded-full opacity-75 ${tunnelUrl ? 'bg-emerald-400' : 'bg-amber-400'}`}></span>
                                            <span className={`relative inline-flex rounded-full h-3 w-3 ${tunnelUrl ? 'bg-emerald-500' : 'bg-amber-500'}`}></span>
                                        </span>
                                        <h4 className={`text-xs font-mono font-bold tracking-widest uppercase ${tunnelUrl ? 'text-emerald-400' : 'text-amber-300'}`}>
                                            {tunnelUrl ? 'Túnel Activo con Orion ID' : 'Token guardado · Sin conexión al relay'}
                                        </h4>
                                    </div>
                                    <span className={`text-[9px] font-mono px-2 py-0.5 border rounded uppercase tracking-widest font-bold ${tunnelUrl ? 'border-emerald-500/30 text-emerald-400 bg-emerald-500/10' : 'border-amber-500/30 text-amber-300 bg-amber-500/10'}`}>
                                        {tunnelUrl ? 'Persistente' : 'Sin relay'}
                                    </span>
                                </div>

                                <div className="space-y-1.5">
                                    <label className="block text-[9px] font-mono text-white/30 uppercase tracking-widest">
                                        URL de Acceso Remoto Seguro
                                    </label>
                                    <div className="flex gap-2">
                                        <div className="flex-1 bg-black/40 border border-white/10 rounded-xl py-2.5 px-4 text-xs font-mono text-aegis-cyan truncate select-all">
                                            {tunnelUrl || 'Sin relay público activo'}
                                        </div>
                                        <button
                                            type="button"
                                            disabled={!tunnelUrl}
                                            onClick={() => { if (tunnelUrl) { navigator.clipboard.writeText(tunnelUrl); alert('¡URL copiado al portapapeles!'); } }}
                                            className="px-4 border border-white/10 rounded-xl hover:bg-white/5 disabled:opacity-40 disabled:cursor-not-allowed transition-colors text-[10px] font-mono text-white/60 hover:text-white uppercase tracking-wider font-bold"
                                        >
                                            Copiar
                                        </button>
                                        <a
                                            href={isSafeHttpUrl(tunnelUrl) || '#'}
                                            target={isSafeHttpUrl(tunnelUrl) ? '_blank' : undefined}
                                            rel="noopener noreferrer"
                                            onClick={(e) => { if (!isSafeHttpUrl(tunnelUrl)) e.preventDefault(); }}
                                            aria-disabled={!isSafeHttpUrl(tunnelUrl)}
                                            className={`px-4 bg-aegis-cyan/20 border border-aegis-cyan/30 rounded-xl transition-colors text-[10px] font-mono text-aegis-cyan uppercase tracking-wider font-bold flex items-center justify-center ${isSafeHttpUrl(tunnelUrl) ? 'hover:bg-aegis-cyan/30' : 'opacity-40 pointer-events-none'}`}
                                        >
                                            Acceder
                                        </a>
                                    </div>
                                </div>

                                <div className="pt-2 border-t border-white/5 flex flex-wrap justify-between items-center gap-2">
                                    <span className="text-[8px] font-mono text-white/20 uppercase tracking-widest">
                                        Aegis Connect v1.0.0
                                    </span>
                                    <div className="flex items-center gap-2">
                                        <button
                                            type="button"
                                            disabled={isSavingOrion}
                                            onClick={handleDisconnectOrion}
                                            className="px-3 py-2 border border-amber-500/25 hover:border-amber-500/45 rounded-xl hover:bg-amber-500/10 transition-all text-[9px] font-mono text-amber-300 uppercase tracking-widest font-bold"
                                        >
                                            Cambiar token
                                        </button>
                                        <button
                                            type="button"
                                            disabled={isSavingOrion}
                                            onClick={handleDisconnectOrion}
                                            className="px-4 py-2 border border-red-500/20 hover:border-red-500/40 rounded-xl hover:bg-red-500/10 transition-all text-[9px] font-mono text-red-400 hover:text-red-500 uppercase tracking-widest font-bold flex items-center gap-1.5"
                                        >
                                            {isSavingOrion ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <X className="w-3.5 h-3.5" />}
                                            Desconectar
                                        </button>
                                    </div>
                                </div>
                            </div>
                        ) : (
                            <form onSubmit={handleSaveOrionToken} className="space-y-4">
                                <div className="space-y-1.5">
                                    <label className="block text-[10px] font-mono text-white/40 uppercase tracking-widest ml-1">
                                        Token de Acceso Aegis Connect
                                    </label>
                                    <input
                                        type="password"
                                        value={orionToken}
                                        onChange={(e) => setOrionToken(e.target.value)}
                                        placeholder="orion_id_tok_live_aegis_..."
                                        className="w-full bg-black/40 border border-white/10 rounded-xl py-3 px-4 text-xs font-mono focus:border-aegis-cyan/50 outline-none text-white placeholder:text-white/10"
                                        required
                                    />
                                    <p className="text-[8px] font-mono text-white/20 uppercase tracking-wider ml-1 mt-1">
                                        Pegá el token generado desde tu panel web de Orion ID para registrar este nodo.
                                    </p>
                                    <a
                                        href="https://orioncrea.com/"
                                        target="_blank"
                                        rel="noopener noreferrer"
                                        className="inline-flex items-center gap-1.5 mt-2 text-[9px] font-mono uppercase tracking-wider text-aegis-cyan hover:underline"
                                    >
                                        <Cloud className="w-3 h-3" />
                                        Abrir Orion ID → Ingresar con Google → Generar Token (Aegis OS)
                                    </a>
                                </div>

                                {orionError && (
                                    <div className="bg-red-500/10 border border-red-500/30 p-3 rounded-xl flex items-center gap-3">
                                        <Terminal className="w-4 h-4 text-red-500" />
                                        <p className="text-[9px] font-mono text-red-400 uppercase tracking-tight">{orionError}</p>
                                    </div>
                                )}

                                {orionSuccess && (
                                    <div className="bg-emerald-500/10 border border-emerald-500/30 p-3 rounded-xl flex items-center gap-3">
                                        <Check className="w-4 h-4 text-emerald-400" />
                                        <p className="text-[9px] font-mono text-emerald-400 uppercase tracking-tight">¡Token vinculado con éxito! Conectando túnel...</p>
                                    </div>
                                )}

                                <button
                                    type="submit"
                                    disabled={isSavingOrion || !orionToken.trim()}
                                    className={`w-full group relative overflow-hidden rounded-xl py-3.5 transition-all duration-500 ${
                                        isSavingOrion || !orionToken.trim()
                                            ? "bg-white/5 border border-white/10 cursor-not-allowed opacity-50"
                                            : "bg-aegis-cyan/10 hover:bg-aegis-cyan/20 border border-aegis-cyan/30 text-aegis-cyan"
                                    }`}
                                >
                                    <div className="relative z-10 flex items-center justify-center gap-3">
                                        {isSavingOrion ? <Loader2 className="w-4 h-4 animate-spin" /> : <Shield className="w-4 h-4" />}
                                        <span className="text-[10px] font-mono font-bold tracking-[0.3em] uppercase">
                                            {isSavingOrion ? 'Vinculando...' : 'Vincular con Orion ID'}
                                        </span>
                                    </div>
                                </button>
                            </form>
                        )}
                    </motion.div>
                )}
            </AnimatePresence>

            <AnimatePresence>
                {showModal && (
                    <KeyModal 
                        tenantId={tenantId}
                        sessionKey={sessionKey}
                        initialKey={editingKey || undefined}
                        onClose={() => setShowModal(false)}
                        onSaved={() => { fetchKeys(); setShowModal(false); }}
                    />
                )}
            </AnimatePresence>

            <AnimatePresence>
                {passwordPromptType && (
                    <div className="fixed inset-0 bg-black/80 backdrop-blur-md flex items-center justify-center z-50 p-4">
                        <motion.div
                            initial={{ scale: 0.95, opacity: 0 }}
                            animate={{ scale: 1, opacity: 1 }}
                            exit={{ scale: 0.95, opacity: 0 }}
                            className="bg-[#0c121b] border border-white/15 rounded-2xl p-6 max-w-md w-full shadow-2xl font-mono text-xs"
                        >
                            <h4 className="text-sm font-bold tracking-widest uppercase text-white mb-4">
                                {passwordPromptType === 'export' ? 'Exportar Llaves' : 'Importar Llaves'}
                            </h4>
                            <p className="text-white/60 mb-4">
                                {passwordPromptType === 'export'
                                    ? 'Establezca una contraseña para proteger y cifrar el archivo de backup (.aegiskey).'
                                    : 'Ingrese la contraseña para descifrar y restaurar las llaves de este backup.'}
                            </p>
                            <form onSubmit={passwordPromptType === 'export' ? handleExportConfirm : handleImportConfirm} className="space-y-4">
                                <div>
                                    <label className="block text-white/40 uppercase tracking-widest mb-1 font-bold">Contraseña</label>
                                    <input
                                        type="password"
                                        value={promptPassword}
                                        onChange={(e) => setPromptPassword(e.target.value)}
                                        placeholder="••••••••••••"
                                        className="w-full bg-black/40 border border-white/10 rounded-lg px-3 py-2 text-white focus:border-aegis-cyan/50 outline-none"
                                        required
                                        autoFocus
                                    />
                                </div>
                                {modalError && <p className="text-red-400 font-bold">{modalError}</p>}
                                <div className="flex gap-3 pt-2">
                                    <button
                                        type="button"
                                        onClick={() => setPasswordPromptType(null)}
                                        className="flex-1 px-4 py-2 border border-white/10 rounded-lg text-white/40 hover:bg-white/5 transition-colors uppercase tracking-widest"
                                    >
                                        {t('cancel')}
                                    </button>
                                    <button
                                        type="submit"
                                        disabled={isProcessingBackup}
                                        className="flex-1 px-4 py-2 bg-aegis-cyan/20 border border-aegis-cyan/30 rounded-lg text-aegis-cyan hover:bg-aegis-cyan/30 transition-colors disabled:opacity-50 uppercase tracking-widest font-bold"
                                    >
                                        {isProcessingBackup ? 'Procesando...' : 'Confirmar'}
                                    </button>
                                </div>
                            </form>
                        </motion.div>
                    </div>
                )}
            </AnimatePresence>
        </div>
    );
};

export default TenantKeyManager;
