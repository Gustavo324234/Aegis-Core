import React, { useCallback, useEffect, useState } from 'react';
import { BellRing, Check, Copy, Loader2, Send, Shield, Unplug } from 'lucide-react';
import { useShallow } from 'zustand/react/shallow';
import { useAegisStore } from '../../store/useAegisStore';
import { useTranslation } from '../../i18n';
import { AnticipatorySettingsCard } from './AnticipatorySettingsCard';

interface ProactiveSettingsState {
    enabled: boolean;
    quiet_hours_start: string;
    quiet_hours_end: string;
    daily_llm_budget: number;
    preferred_channels: string[];
}

interface TelegramStatusState {
    configured: boolean;
    enabled: boolean;
    linked: boolean;
    linked_chat_id: number | null;
    pairing_active: boolean;
}

const CHANNEL_OPTIONS = [
    { id: 'web', labelKey: 'proactive_channel_web' },
    { id: 'whatsapp', labelKey: 'proactive_channel_whatsapp' },
    { id: 'telegram', labelKey: 'proactive_channel_telegram' },
] as const;

export const Proactive247SettingsCard: React.FC = () => {
    const { t } = useTranslation();
    const { tenantId, sessionKey } = useAegisStore(
        useShallow((s) => ({ tenantId: s.tenantId, sessionKey: s.sessionKey })),
    );

    const [settings, setSettings] = useState<ProactiveSettingsState>({
        enabled: false,
        quiet_hours_start: '23:00',
        quiet_hours_end: '08:00',
        daily_llm_budget: 30,
        preferred_channels: ['web', 'whatsapp', 'telegram'],
    });
    const [savingSettings, setSavingSettings] = useState(false);
    const [settingsMsg, setSettingsMsg] = useState<string | null>(null);

    const [tgStatus, setTgStatus] = useState<TelegramStatusState>({
        configured: false,
        enabled: false,
        linked: false,
        linked_chat_id: null,
        pairing_active: false,
    });
    const [botToken, setBotToken] = useState('');
    const [pairingCode, setPairingCode] = useState<string | null>(null);
    const [copiedCode, setCopiedCode] = useState(false);
    const [tgBusy, setTgBusy] = useState(false);
    const [tgError, setTgError] = useState<string | null>(null);

    const loadAll = useCallback(async () => {
        if (!tenantId || !sessionKey) return;
        const headers = {
            'x-citadel-tenant': tenantId,
            'x-citadel-key': sessionKey,
        };
        try {
            const [sRes, tgRes] = await Promise.all([
                fetch('/api/personal/proactive/settings', { headers }),
                fetch('/api/telegram/status', { headers }),
            ]);
            if (sRes.ok) {
                const sData = await sRes.json();
                setSettings({
                    enabled: Boolean(sData.enabled),
                    quiet_hours_start: String(sData.quiet_hours_start || '23:00'),
                    quiet_hours_end: String(sData.quiet_hours_end || '08:00'),
                    daily_llm_budget: Number(sData.daily_llm_budget || 30),
                    preferred_channels: Array.isArray(sData.preferred_channels)
                        ? sData.preferred_channels
                        : [],
                });
            }
            if (tgRes.ok) {
                const tgData = await tgRes.json();
                setTgStatus(tgData as TelegramStatusState);
            }
        } catch {
            // Silent
        }
    }, [tenantId, sessionKey]);

    useEffect(() => {
        void loadAll();
    }, [loadAll]);

    const saveProactiveSettings = async (next: ProactiveSettingsState) => {
        if (!tenantId || !sessionKey) return;
        setSavingSettings(true);
        setSettingsMsg(null);
        try {
            const res = await fetch('/api/personal/proactive/settings', {
                method: 'PUT',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
                body: JSON.stringify(next),
            });
            if (!res.ok) {
                const err = await res.json().catch(() => ({}));
                throw new Error(err?.error || `HTTP ${res.status}`);
            }
            const data = await res.json();
            setSettings({
                enabled: Boolean(data.enabled),
                quiet_hours_start: String(data.quiet_hours_start || next.quiet_hours_start),
                quiet_hours_end: String(data.quiet_hours_end || next.quiet_hours_end),
                daily_llm_budget: Number(data.daily_llm_budget || next.daily_llm_budget),
                preferred_channels: Array.isArray(data.preferred_channels)
                    ? data.preferred_channels
                    : [],
            });
            setSettingsMsg(t('proactive_settings_saved'));
        } catch (err) {
            setSettingsMsg(err instanceof Error ? err.message : 'Error');
        } finally {
            setSavingSettings(false);
        }
    };

    const toggleChannel = (ch: string) => {
        const exists = settings.preferred_channels.includes(ch);
        const preferred_channels = exists
            ? settings.preferred_channels.filter((c) => c !== ch)
            : [...settings.preferred_channels, ch];
        setSettings((prev) => ({ ...prev, preferred_channels }));
    };

    const handlePairStart = async () => {
        if (!tenantId || !sessionKey) return;
        setTgBusy(true);
        setTgError(null);
        try {
            const res = await fetch('/api/telegram/pair-start', {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
                body: JSON.stringify({
                    bot_token: botToken.trim() ? botToken.trim() : undefined,
                }),
            });
            const data = await res.json().catch(() => ({}));
            if (!res.ok) {
                throw new Error(data?.error || `HTTP ${res.status}`);
            }
            setPairingCode(String(data.pairing_code || ''));
            setBotToken('');
            await loadAll();
        } catch (err) {
            setTgError(err instanceof Error ? err.message : 'Error');
        } finally {
            setTgBusy(false);
        }
    };

    const handleUnlinkTelegram = async () => {
        if (!tenantId || !sessionKey) return;
        setTgBusy(true);
        setTgError(null);
        try {
            await fetch('/api/telegram/unlink', {
                method: 'POST',
                headers: {
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
            });
            setPairingCode(null);
            await loadAll();
        } catch (err) {
            setTgError(err instanceof Error ? err.message : 'Error');
        } finally {
            setTgBusy(false);
        }
    };

    const copyCommand = async () => {
        if (!pairingCode) return;
        await navigator.clipboard?.writeText(`/start ${pairingCode}`).catch(() => {});
        setCopiedCode(true);
        setTimeout(() => setCopiedCode(false), 1500);
    };

    return (
        <div className="space-y-4">
            {/* 24/7 Proactive Mode */}
            <div className="rounded-2xl border border-white/10 bg-black/35 p-4 space-y-4">
                <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3">
                    <div className="flex items-start gap-2.5">
                        <BellRing className="w-5 h-5 text-amber-400 shrink-0 mt-0.5" />
                        <div>
                            <h3 className="text-sm font-semibold text-white">
                                {t('proactive_247_title')}
                            </h3>
                            <p className="text-xs text-white/55 mt-0.5 flex items-start gap-1.5">
                                <Shield className="w-3.5 h-3.5 text-emerald-400 shrink-0 mt-0.5" />
                                <span>{t('proactive_247_privacy')}</span>
                            </p>
                        </div>
                    </div>
                    <button
                        type="button"
                        role="switch"
                        aria-checked={settings.enabled}
                        disabled={savingSettings}
                        onClick={() => {
                            const next = { ...settings, enabled: !settings.enabled };
                            setSettings(next);
                            void saveProactiveSettings(next);
                        }}
                        className={`px-3 py-1.5 rounded-lg text-xs font-medium border transition-colors shrink-0 ${
                            settings.enabled
                                ? 'bg-emerald-500/20 border-emerald-500/40 text-emerald-200'
                                : 'bg-white/5 border-white/15 text-white/60 hover:text-white'
                        }`}
                    >
                        {settings.enabled ? t('proactive_enabled') : t('proactive_disabled')}
                    </button>
                </div>

                {/* Channels */}
                <div>
                    <div className="text-xs font-medium text-white/80 mb-2">
                        {t('proactive_channels_label')}
                    </div>
                    <div className="flex flex-wrap gap-2">
                        {CHANNEL_OPTIONS.map((opt) => {
                            const active = settings.preferred_channels.includes(opt.id);
                            return (
                                <button
                                    key={opt.id}
                                    type="button"
                                    onClick={() => toggleChannel(opt.id)}
                                    className={`px-3 py-1.5 rounded-lg text-xs border transition-colors ${
                                        active
                                            ? 'bg-aegis-cyan/15 border-aegis-cyan/40 text-aegis-cyan'
                                            : 'bg-white/5 border-white/10 text-white/55 hover:text-white'
                                    }`}
                                >
                                    {t(opt.labelKey)}
                                </button>
                            );
                        })}
                    </div>
                    <p className="text-[11px] text-white/45 mt-1.5">
                        {t('proactive_channels_empty_hint')}
                    </p>
                </div>

                {/* Quiet hours + Daily LLM budget */}
                <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
                    <div>
                        <label className="block text-[11px] text-white/60 mb-1">
                            {t('proactive_quiet_start')}
                        </label>
                        <input
                            type="time"
                            value={settings.quiet_hours_start}
                            onChange={(e) =>
                                setSettings((prev) => ({
                                    ...prev,
                                    quiet_hours_start: e.target.value,
                                }))
                            }
                            className="w-full px-2.5 py-1.5 rounded-lg bg-black/50 border border-white/10 text-xs text-white"
                        />
                    </div>
                    <div>
                        <label className="block text-[11px] text-white/60 mb-1">
                            {t('proactive_quiet_end')}
                        </label>
                        <input
                            type="time"
                            value={settings.quiet_hours_end}
                            onChange={(e) =>
                                setSettings((prev) => ({
                                    ...prev,
                                    quiet_hours_end: e.target.value,
                                }))
                            }
                            className="w-full px-2.5 py-1.5 rounded-lg bg-black/50 border border-white/10 text-xs text-white"
                        />
                    </div>
                    <div>
                        <label className="block text-[11px] text-white/60 mb-1">
                            {t('proactive_daily_budget')} ({settings.daily_llm_budget})
                        </label>
                        <input
                            type="range"
                            min={5}
                            max={200}
                            step={5}
                            value={settings.daily_llm_budget}
                            onChange={(e) =>
                                setSettings((prev) => ({
                                    ...prev,
                                    daily_llm_budget: Number(e.target.value),
                                }))
                            }
                            className="w-full accent-cyan-400"
                        />
                    </div>
                </div>

                <div className="flex items-center justify-between gap-2">
                    <span className="text-[11px] text-aegis-cyan">{settingsMsg}</span>
                    <button
                        type="button"
                        disabled={savingSettings}
                        onClick={() => void saveProactiveSettings(settings)}
                        className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-white/10 hover:bg-white/15 border border-white/20 text-xs font-medium text-white disabled:opacity-50"
                    >
                        {savingSettings && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
                        {t('save')}
                    </button>
                </div>
            </div>

            {/* Telegram Bot Card */}
            <div className="rounded-2xl border border-white/10 bg-black/35 p-4 space-y-3">
                <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-2">
                    <div className="flex items-center gap-2.5">
                        <Send className="w-5 h-5 text-sky-400 shrink-0" />
                        <div>
                            <h3 className="text-sm font-semibold text-white">Telegram Bot</h3>
                            <p className="text-xs text-white/55">
                                {tgStatus.linked
                                    ? `${t('telegram_linked_chat')} #${tgStatus.linked_chat_id}`
                                    : t('telegram_not_linked')}
                            </p>
                        </div>
                    </div>
                    {tgStatus.linked && (
                        <button
                            type="button"
                            disabled={tgBusy}
                            onClick={() => void handleUnlinkTelegram()}
                            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-red-500/15 hover:bg-red-500/25 border border-red-500/30 text-xs text-red-300 disabled:opacity-50"
                        >
                            <Unplug className="w-3.5 h-3.5" />
                            {t('telegram_unlink')}
                        </button>
                    )}
                </div>

                <div className="flex flex-col sm:flex-row gap-2">
                    <input
                        type="password"
                        value={botToken}
                        onChange={(e) => setBotToken(e.target.value)}
                        placeholder={
                            tgStatus.configured
                                ? t('telegram_token_saved_placeholder')
                                : t('telegram_token_placeholder')
                        }
                        className="flex-1 px-3 py-1.5 rounded-lg bg-black/50 border border-white/10 text-xs text-white placeholder:text-white/35"
                    />
                    <button
                        type="button"
                        disabled={tgBusy || (!botToken.trim() && !tgStatus.configured)}
                        onClick={() => void handlePairStart()}
                        className="inline-flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-lg bg-sky-500/20 hover:bg-sky-500/30 border border-sky-500/35 text-xs font-medium text-sky-200 disabled:opacity-50"
                    >
                        {tgBusy && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
                        {t('telegram_generate_code')}
                    </button>
                </div>

                {pairingCode && (
                    <div className="flex items-center justify-between gap-2 rounded-lg border border-sky-500/30 bg-sky-500/10 px-3 py-2">
                        <div className="text-xs text-sky-100">
                            {t('telegram_send_command')}{' '}
                            <code className="font-mono font-bold text-white">
                                /start {pairingCode}
                            </code>
                        </div>
                        <button
                            type="button"
                            onClick={() => void copyCommand()}
                            className="inline-flex items-center gap-1 px-2 py-1 rounded bg-black/30 text-[11px] text-sky-200 hover:text-white"
                        >
                            {copiedCode ? (
                                <Check className="w-3.5 h-3.5 text-emerald-400" />
                            ) : (
                                <Copy className="w-3.5 h-3.5" />
                            )}
                            {copiedCode ? t('copied') : t('copy')}
                        </button>
                    </div>
                )}

                {tgError && <p className="text-xs text-red-400">{tgError}</p>}
            </div>

            {/* CORE-472: modo anticipatorio, umbrales y Standing Orders */}
            <AnticipatorySettingsCard />
        </div>
    );
};
