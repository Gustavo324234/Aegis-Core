import React, { useEffect, useState } from 'react';
import { motion } from 'framer-motion';
import { Shield, Loader2, Sparkles, User, Lock, Key, CheckCircle2, AlertCircle, Plus, Trash2, ExternalLink } from 'lucide-react';
import { useShallow } from 'zustand/react/shallow';
import { useAegisStore } from '../store/useAegisStore';
import { useTranslation } from '../i18n';
import { LanguageSwitcher } from './LanguageSwitcher';

interface PersonalQuickSetupProps {
    setupToken?: string | null;
    onSwitchToEnterprise?: () => void;
}

interface ProviderOption {
    id: string;
    nameEs: string;
    nameEn: string;
    defaultModel: string;
    requiresKey: boolean;
    placeholder: string;
    keyUrl?: string;
}

const BASE_PROVIDERS: ProviderOption[] = [
    { id: 'gemini', nameEs: 'Google Gemini (Gratis AI Studio)', nameEn: 'Google Gemini (Free AI Studio)', defaultModel: 'gemini-2.5-flash', requiresKey: true, placeholder: 'AIzaSy...', keyUrl: 'https://aistudio.google.com/apikey' },
    { id: 'groq', nameEs: 'Groq (Gratis ultra rápido)', nameEn: 'Groq (Free ultra-fast)', defaultModel: 'openai/gpt-oss-120b', requiresKey: true, placeholder: 'gsk_...', keyUrl: 'https://console.groq.com/keys' },
    { id: 'openrouter', nameEs: 'OpenRouter (Gratis :free o Pagos)', nameEn: 'OpenRouter (Free :free or Paid)', defaultModel: 'openrouter/free', requiresKey: true, placeholder: 'sk-or-v1-...', keyUrl: 'https://openrouter.ai/keys' },
    { id: 'cerebras', nameEs: 'Cerebras (Gratis ultra rápido)', nameEn: 'Cerebras (Free ultra-fast)', defaultModel: 'llama-3.3-70b', requiresKey: true, placeholder: 'csk-...', keyUrl: 'https://cloud.cerebras.ai/' },
    { id: 'sambanova', nameEs: 'SambaNova (Tier gratuito)', nameEn: 'SambaNova (Free tier)', defaultModel: 'Meta-Llama-3.3-70B-Instruct', requiresKey: true, placeholder: 'sn_...', keyUrl: 'https://cloud.sambanova.ai/apis' },
    { id: 'github', nameEs: 'GitHub Models (Gratis con PAT)', nameEn: 'GitHub Models (Free with PAT)', defaultModel: 'gpt-4o-mini', requiresKey: true, placeholder: 'ghp_...', keyUrl: 'https://github.com/settings/tokens' },
    { id: 'mistral', nameEs: 'Mistral AI (Tier gratuito)', nameEn: 'Mistral AI (Free tier)', defaultModel: 'mistral-small-latest', requiresKey: true, placeholder: 'mis-...', keyUrl: 'https://console.mistral.ai/api-keys/' },
    { id: 'cohere', nameEs: 'Cohere (Trial gratuito)', nameEn: 'Cohere (Free trial)', defaultModel: 'command-r-plus', requiresKey: true, placeholder: 'co_...', keyUrl: 'https://dashboard.cohere.com/api-keys' },
    { id: 'nvidia', nameEs: 'NVIDIA NIM (Créditos gratis)', nameEn: 'NVIDIA NIM (Free credits)', defaultModel: 'meta/llama-3.3-70b-instruct', requiresKey: true, placeholder: 'nvapi-...', keyUrl: 'https://build.nvidia.com/' },
    { id: 'fireworks', nameEs: 'Fireworks AI', nameEn: 'Fireworks AI', defaultModel: 'accounts/fireworks/models/llama-v3p3-70b-instruct', requiresKey: true, placeholder: 'fw_...', keyUrl: 'https://fireworks.ai/account/api-keys' },
    { id: 'together', nameEs: 'Together AI', nameEn: 'Together AI', defaultModel: 'meta-llama/Llama-3.3-70B-Instruct-Turbo', requiresKey: true, placeholder: 'tgp_...', keyUrl: 'https://api.together.xyz/settings/api-keys' },
    { id: 'deepseek', nameEs: 'DeepSeek (Económico)', nameEn: 'DeepSeek (Low-cost)', defaultModel: 'deepseek-chat', requiresKey: true, placeholder: 'sk-...', keyUrl: 'https://platform.deepseek.com/api_keys' },
    { id: 'ollama', nameEs: 'Ollama Local (Gratis sin API Key)', nameEn: 'Ollama Local (Free, no API key)', defaultModel: 'llama3.2', requiresKey: false, placeholder: '' },
    { id: 'lm_studio', nameEs: 'LM Studio Local (Sin API Key)', nameEn: 'LM Studio Local (No API key)', defaultModel: 'local-model', requiresKey: false, placeholder: '' },
    { id: 'llama_cpp', nameEs: 'llama.cpp Server Local (Sin API Key)', nameEn: 'llama.cpp Server Local (No API key)', defaultModel: 'local-model', requiresKey: false, placeholder: '' },
    { id: 'mlx', nameEs: 'MLX Local (Apple Silicon, Sin API Key)', nameEn: 'MLX Local (Apple Silicon, No API key)', defaultModel: 'local-model', requiresKey: false, placeholder: '' },
    { id: 'openai', nameEs: 'OpenAI', nameEn: 'OpenAI', defaultModel: 'openai/gpt-4o-mini', requiresKey: true, placeholder: 'sk-proj-...', keyUrl: 'https://platform.openai.com/api-keys' },
    { id: 'anthropic', nameEs: 'Anthropic Claude (vía OpenRouter)', nameEn: 'Anthropic Claude (via OpenRouter)', defaultModel: 'anthropic/claude-sonnet-4-6', requiresKey: true, placeholder: 'sk-or-v1-...', keyUrl: 'https://openrouter.ai/keys' },
];

export const PersonalQuickSetup: React.FC<PersonalQuickSetupProps> = ({ setupToken, onSwitchToEnterprise }) => {
    const { t, lang } = useTranslation();
    const { setAuth, setEngineConfigured, fetchSystemState } = useAegisStore(
        useShallow((s) => ({
            setAuth: s.setAuth,
            setEngineConfigured: s.setEngineConfigured,
            fetchSystemState: s.fetchSystemState,
        })),
    );
    const [token, setToken] = useState(setupToken ?? '');
    const [autoDetectedToken, setAutoDetectedToken] = useState(Boolean(setupToken));
    const [requiresSetupToken, setRequiresSetupToken] = useState(true);
    const [showManualToken, setShowManualToken] = useState(false);
    const [systemEngineReady, setSystemEngineReady] = useState(false);
    const [username, setUsername] = useState('');
    const [passphrase, setPassphrase] = useState('');
    const [provider, setProvider] = useState('gemini');
    const [apiKey, setApiKey] = useState('');
    const [extraKeys, setExtraKeys] = useState<Array<{ provider: string; apiKey: string }>>([]);
    const [isSubmitting, setIsSubmitting] = useState(false);
    const [error, setError] = useState<string | null>(null);
    const [success, setSuccess] = useState(false);

    useEffect(() => {
        if (setupToken) {
            setToken(setupToken);
            setAutoDetectedToken(true);
        }
    }, [setupToken]);

    useEffect(() => {
        let active = true;
        fetch('/api/auth/bootstrap-status')
            .then((res) => (res.ok ? res.json() : null))
            .then((data: { requires_setup_token?: boolean } | null) => {
                if (!active || !data) return;
                if (data.requires_setup_token === false) {
                    setRequiresSetupToken(false);
                    setAutoDetectedToken(true);
                }
            })
            .catch(() => {});
        if (!setupToken) {
            fetch('/__aegis_local_setup')
                .then((res) => (res.ok ? res.json() : null))
                .then((data: { setup_token?: string | null } | null) => {
                    if (!active || !data?.setup_token) return;
                    setToken((prev) => prev || data.setup_token || '');
                    setAutoDetectedToken(true);
                })
                .catch(() => {});
        }
        fetch('/api/engine/status')
            .then((res) => (res.ok ? res.json() : null))
            .then((data: { configured?: boolean } | null) => {
                if (!active || !data?.configured) return;
                setSystemEngineReady(true);
                setProvider((prev) => (prev === 'gemini' ? 'system' : prev));
            })
            .catch(() => {});
        return () => {
            active = false;
        };
    }, [setupToken]);

    const localizedBaseProviders = BASE_PROVIDERS.map((p) => ({
        ...p,
        name: lang === 'en' ? p.nameEn : p.nameEs,
    }));

    const providers = systemEngineReady
        ? [
              {
                  id: 'system',
                  name: t('pqs_provider_system_env'),
                  nameEs: t('pqs_provider_system_env'),
                  nameEn: t('pqs_provider_system_env'),
                  defaultModel: 'openrouter/free',
                  requiresKey: false,
                  placeholder: '',
              },
              ...localizedBaseProviders,
          ]
        : localizedBaseProviders;

    const activeProvider = providers.find((p) => p.id === provider) || providers[0];

    const handleSubmit = async (e: React.FormEvent) => {
        e.preventDefault();
        setError(null);

        const cleanToken = token.trim();
        if (requiresSetupToken && !cleanToken) {
            setError(t('pqs_err_token'));
            setShowManualToken(true);
            return;
        }

        const cleanUsername = username.trim().toLowerCase();
        if (!cleanUsername) {
            setError(t('pqs_err_username'));
            return;
        }
        if (cleanUsername === 'admin') {
            setError(t('pqs_err_reserved_admin'));
            return;
        }

        if (passphrase.length < 8) {
            setError(t('pqs_err_password_len'));
            return;
        }

        if (activeProvider.requiresKey && !apiKey.trim()) {
            setError(t('pqs_err_api_key', { name: activeProvider.name }));
            return;
        }

        setIsSubmitting(true);

        try {
            const payload: Record<string, unknown> = {
                username: cleanUsername,
                passphrase: passphrase,
                provider: provider === 'system' ? 'openrouter' : provider,
                model_name: activeProvider.defaultModel,
            };
            if (cleanToken) {
                payload.setup_token = cleanToken;
            }

            if (activeProvider.requiresKey) {
                payload.api_key = apiKey.trim();
            }

            const cleanedExtras = extraKeys
                .filter((k) => k.apiKey.trim().length > 0)
                .map((k) => ({ provider: k.provider, api_key: k.apiKey.trim() }));
            if (cleanedExtras.length > 0) {
                payload.extra_keys = cleanedExtras;
            }

            const res = await fetch('/api/auth/quick-personal-setup', {
                method: 'POST',
                headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify(payload),
            });

            if (res.ok) {
                const data = (await res.json().catch(() => ({}))) as { session_token?: string };
                if (!data.session_token) {
                    setError(t('pqs_err_generic'));
                    return;
                }
                setSuccess(true);
                // Iniciar sesión y marcar motor configurado
                setAuth(cleanUsername, data.session_token, { isOwner: true });
                setEngineConfigured(true);
                await fetchSystemState();
            } else {
                const data = await res.json().catch(() => ({}));
                const detail = (data as { detail?: string; error?: string; message?: string }).detail ||
                               (data as { error?: string }).error ||
                               (data as { message?: string }).message ||
                               t('pqs_err_generic');
                setError(detail);
            }
        } catch {
            setError(t('pqs_err_network'));
        } finally {
            setIsSubmitting(false);
        }
    };

    if (success) {
        return (
            <div className="flex flex-col items-center justify-center min-h-screen bg-black p-6">
                <motion.div 
                    initial={{ scale: 0.9, opacity: 0 }}
                    animate={{ scale: 1, opacity: 1 }}
                    className="glass p-10 rounded-3xl border border-emerald-500/30 flex flex-col items-center text-center max-w-md space-y-4"
                >
                    <div className="p-4 rounded-full bg-emerald-500/10">
                        <CheckCircle2 className="w-12 h-12 text-emerald-400" />
                    </div>
                    <h1 className="text-xl font-bold tracking-wider uppercase text-white">{t('pqs_welcome_title')}</h1>
                    <p className="text-xs font-mono text-white/50 leading-relaxed">
                        {t('pqs_welcome_desc')}
                    </p>
                </motion.div>
            </div>
        );
    }

    return (
        <div className="flex flex-col items-center justify-center min-h-screen bg-black p-6 relative overflow-hidden">
            <div className="absolute top-4 right-4 z-20">
                <LanguageSwitcher />
            </div>

            {/* Ambient Background Glow */}
            <div className="absolute top-0 left-0 w-full h-full pointer-events-none">
                <div className="absolute top-1/2 left-1/2 -translate-x-1/2 -translate-y-1/2 w-[700px] h-[700px] bg-aegis-cyan/10 rounded-full blur-[140px]" />
                <div className="absolute top-0 left-0 w-full h-full bg-[radial-gradient(circle_at_50%_50%,rgba(255,255,255,0.03)_0%,transparent_100%)]" />
            </div>

            <motion.div 
                initial={{ y: 20, opacity: 0 }}
                animate={{ y: 0, opacity: 1 }}
                className="w-full max-w-md relative z-10"
            >
                {/* Header Card */}
                <div className="flex flex-col items-center mb-8 text-center">
                    <div className="p-4 rounded-2xl bg-white/5 border border-white/10 mb-4 shadow-xl">
                        <Shield className="w-10 h-10 text-aegis-cyan" />
                    </div>
                    <h1 className="text-2xl font-bold tracking-wider text-white uppercase flex items-center gap-2">
                        <span>Aegis</span>
                        <span className="text-aegis-cyan">Personal</span>
                    </h1>
                    <p className="text-xs font-mono text-white/50 mt-1 max-w-xs">
                        {t('pqs_subtitle')}
                    </p>
                </div>

                {/* Form Card */}
                <div className="glass p-8 rounded-3xl border border-white/10 shadow-2xl space-y-6">
                    {error && (
                        <div className="p-3.5 rounded-xl bg-red-500/10 border border-red-500/20 flex items-center gap-2 text-xs font-mono text-red-400">
                            <AlertCircle className="w-4 h-4 shrink-0" />
                            <span>{error}</span>
                        </div>
                    )}

                    <form onSubmit={handleSubmit} className="space-y-4">
                        {/* Setup Token (auto-detected locally when available) */}
                        {autoDetectedToken && !showManualToken ? (
                            <div className="px-3.5 py-2.5 rounded-xl bg-emerald-500/10 border border-emerald-500/25 flex items-center justify-between gap-2 text-[11px] font-mono text-emerald-300">
                                <span className="flex items-center gap-2">
                                    <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0" />
                                    <span>{t('pqs_local_verified')}</span>
                                </span>
                                <button
                                    type="button"
                                    onClick={() => setShowManualToken(true)}
                                    className="text-[10px] text-white/50 hover:text-white underline shrink-0"
                                >
                                    {t('pqs_edit_token')}
                                </button>
                            </div>
                        ) : (
                            <div className="space-y-1.5">
                                <label className="text-[11px] font-mono uppercase tracking-wider text-white/60 flex items-center gap-1.5">
                                    <Shield className="w-3.5 h-3.5 text-aegis-cyan" />
                                    <span>{t('pqs_setup_token_label')}</span>
                                </label>
                                <input
                                    type="text"
                                    value={token}
                                    onChange={(e) => setToken(e.target.value)}
                                    placeholder="SETUP-XXXX-XXXX"
                                    required
                                    autoFocus={!token}
                                    className="w-full px-4 py-2.5 rounded-xl bg-white/5 border border-white/10 text-white placeholder-white/20 text-sm focus:outline-none focus:border-aegis-cyan transition-colors font-mono"
                                />
                                <p className="text-[10px] font-mono text-white/40">
                                    {t('pqs_setup_token_hint')}
                                </p>
                            </div>
                        )}

                        {/* Username */}
                        <div className="space-y-1.5">
                            <label className="text-[11px] font-mono uppercase tracking-wider text-white/60 flex items-center gap-1.5">
                                <User className="w-3.5 h-3.5 text-aegis-cyan" />
                                <span>{t('pqs_username_label')}</span>
                            </label>
                            <input
                                type="text"
                                value={username}
                                onChange={(e) => setUsername(e.target.value)}
                                placeholder={t('pqs_username_placeholder')}
                                required
                                autoFocus={autoDetectedToken && !showManualToken}
                                className="w-full px-4 py-2.5 rounded-xl bg-white/5 border border-white/10 text-white placeholder-white/20 text-sm focus:outline-none focus:border-aegis-cyan transition-colors"
                            />
                        </div>

                        {/* Password */}
                        <div className="space-y-1.5">
                            <label className="text-[11px] font-mono uppercase tracking-wider text-white/60 flex items-center gap-1.5">
                                <Lock className="w-3.5 h-3.5 text-aegis-cyan" />
                                <span>{t('pqs_password_label')}</span>
                            </label>
                            <input
                                type="password"
                                value={passphrase}
                                onChange={(e) => setPassphrase(e.target.value)}
                                placeholder="••••••••"
                                required
                                minLength={8}
                                className="w-full px-4 py-2.5 rounded-xl bg-white/5 border border-white/10 text-white placeholder-white/20 text-sm focus:outline-none focus:border-aegis-cyan transition-colors"
                            />
                        </div>

                        {/* AI Provider */}
                        <div className="space-y-1.5">
                            <label className="text-[11px] font-mono uppercase tracking-wider text-white/60 flex items-center gap-1.5">
                                <Sparkles className="w-3.5 h-3.5 text-aegis-purple" />
                                <span>{t('pqs_provider_label')}</span>
                            </label>
                            <select
                                value={provider}
                                onChange={(e) => setProvider(e.target.value)}
                                className="w-full px-4 py-2.5 rounded-xl bg-white/5 border border-white/10 text-white text-sm focus:outline-none focus:border-aegis-cyan transition-colors"
                            >
                                {providers.map((p) => (
                                    <option key={p.id} value={p.id} className="bg-neutral-900 text-white">
                                        {p.name}
                                    </option>
                                ))}
                            </select>
                            <p className="text-[10px] font-mono text-white/40 leading-relaxed">
                                {t('pqs_provider_tip')}
                            </p>
                        </div>

                        {/* API Key (if required) */}
                        {activeProvider.requiresKey && (
                            <div className="space-y-1.5">
                                <div className="flex items-center justify-between gap-2">
                                    <label className="text-[11px] font-mono uppercase tracking-wider text-white/60 flex items-center gap-1.5 min-w-0 truncate">
                                        <Key className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                                        <span className="truncate">{t('pqs_api_key_label', { name: activeProvider.name })}</span>
                                    </label>
                                    {activeProvider.keyUrl && (
                                        <a
                                            href={activeProvider.keyUrl}
                                            target="_blank"
                                            rel="noopener noreferrer"
                                            className="inline-flex items-center gap-1 text-[10px] font-mono text-aegis-cyan hover:text-aegis-cyan/80 transition-colors shrink-0 whitespace-nowrap"
                                        >
                                            <span>{lang === 'en' ? 'Get free API key' : 'Obtener API key gratis'}</span>
                                            <ExternalLink className="w-2.5 h-2.5" />
                                        </a>
                                    )}
                                </div>
                                <input
                                    type="password"
                                    value={apiKey}
                                    onChange={(e) => setApiKey(e.target.value)}
                                    placeholder={activeProvider.placeholder}
                                    required
                                    className="w-full px-4 py-2.5 rounded-xl bg-white/5 border border-white/10 text-white placeholder-white/20 text-sm focus:outline-none focus:border-aegis-cyan transition-colors font-mono"
                                />
                            </div>
                        )}

                        {/* Optional Backup Keys (anti-429) */}
                        <div className="space-y-2 pt-1">
                            <div className="flex items-center justify-between gap-2">
                                <span className="text-[11px] font-mono uppercase tracking-wider text-white/50">
                                    {t('pqs_backup_keys_title')}
                                </span>
                                {extraKeys.length < 3 && (
                                    <button
                                        type="button"
                                        onClick={() =>
                                            setExtraKeys((prev) => [
                                                ...prev,
                                                {
                                                    provider: prev.length === 0 ? 'groq' : prev.length === 1 ? 'openrouter' : 'cerebras',
                                                    apiKey: '',
                                                },
                                            ])
                                        }
                                        className="flex items-center gap-1 text-[10px] font-mono text-aegis-cyan hover:text-aegis-cyan/80 transition-colors"
                                    >
                                        <Plus className="w-3 h-3" />
                                        <span>{t('pqs_add_backup_key')}</span>
                                    </button>
                                )}
                            </div>
                            {extraKeys.length === 0 && (
                                <p className="text-[10px] font-mono text-white/35 leading-relaxed">
                                    {t('pqs_backup_keys_hint')}
                                </p>
                            )}
                            {extraKeys.map((row, idx) => {
                                const rowProv = localizedBaseProviders.find((p) => p.id === row.provider) || localizedBaseProviders[0];
                                return (
                                    <div key={`extra-key-${idx}`} className="flex items-center gap-1.5">
                                        <select
                                            value={row.provider}
                                            onChange={(e) =>
                                                setExtraKeys((prev) =>
                                                    prev.map((item, i) => (i === idx ? { ...item, provider: e.target.value } : item)),
                                                )
                                            }
                                            className="w-36 shrink-0 px-2 py-2 rounded-lg bg-white/5 border border-white/10 text-white text-[11px] focus:outline-none focus:border-aegis-cyan"
                                        >
                                            {localizedBaseProviders
                                                .filter((p) => p.requiresKey)
                                                .map((p) => (
                                                    <option key={p.id} value={p.id} className="bg-neutral-900 text-white">
                                                        {p.id}
                                                    </option>
                                                ))}
                                        </select>
                                        <input
                                            type="password"
                                            value={row.apiKey}
                                            onChange={(e) =>
                                                setExtraKeys((prev) =>
                                                    prev.map((item, i) => (i === idx ? { ...item, apiKey: e.target.value } : item)),
                                                )
                                            }
                                            placeholder={rowProv.placeholder}
                                            className="flex-1 min-w-0 px-2.5 py-2 rounded-lg bg-white/5 border border-white/10 text-white placeholder-white/20 text-xs font-mono focus:outline-none focus:border-aegis-cyan"
                                        />
                                        <button
                                            type="button"
                                            onClick={() => setExtraKeys((prev) => prev.filter((_, i) => i !== idx))}
                                            className="p-2 rounded-lg text-white/40 hover:text-red-400 hover:bg-red-500/10 transition-colors"
                                            title={t('pqs_remove_backup_key')}
                                            aria-label={t('pqs_remove_backup_key')}
                                        >
                                            <Trash2 className="w-3.5 h-3.5" />
                                        </button>
                                    </div>
                                );
                            })}
                        </div>

                        {/* Submit Button */}
                        <button
                            type="submit"
                            disabled={isSubmitting}
                            className="w-full mt-4 py-3 rounded-xl bg-aegis-cyan hover:bg-aegis-cyan/90 text-black font-bold uppercase tracking-wider text-xs flex items-center justify-center gap-2 shadow-lg shadow-aegis-cyan/20 transition-all disabled:opacity-50"
                        >
                            {isSubmitting ? (
                                <>
                                    <Loader2 className="w-4 h-4 animate-spin" />
                                    <span>{t('pqs_starting')}</span>
                                </>
                            ) : (
                                <span>{t('pqs_submit')}</span>
                            )}
                        </button>

                        {onSwitchToEnterprise && (
                            <div className="pt-1 text-center">
                                <button
                                    type="button"
                                    onClick={onSwitchToEnterprise}
                                    className="text-[10px] font-mono text-white/35 hover:text-white/70 transition-colors underline"
                                >
                                    {t('pqs_switch_enterprise')}
                                </button>
                            </div>
                        )}
                    </form>
                </div>
            </motion.div>
        </div>
    );
};
