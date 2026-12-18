import React, { useCallback, useEffect, useState } from 'react';
import { Loader2, Save, SlidersHorizontal } from 'lucide-react';
import { useShallow } from 'zustand/react/shallow';
import { useAegisStore } from '../../store/useAegisStore';
import { useTranslation } from '../../i18n';
import { StandingOrdersPanel } from './StandingOrdersPanel';
import type { RadarSettings } from './radarTypes';

const MODES: { id: 'off' | 'shadow' | 'active'; labelKey: string; hintKey: string }[] = [
    { id: 'off', labelKey: 'radar_mode_off', hintKey: 'radar_mode_off_hint' },
    { id: 'shadow', labelKey: 'radar_mode_shadow', hintKey: 'radar_mode_shadow_hint' },
    { id: 'active', labelKey: 'radar_mode_active', hintKey: 'radar_mode_active_hint' },
];

const DEFAULT_SETTINGS: RadarSettings = {
    mode: 'active',
    thresholds: {
        min_ambient_score: 0.45,
        min_contextual_score: 0.65,
        min_push_score: 0.8,
    },
};

export const AnticipatorySettingsCard: React.FC = () => {
    const { t } = useTranslation();
    const { tenantId, sessionKey } = useAegisStore(
        useShallow((s) => ({ tenantId: s.tenantId, sessionKey: s.sessionKey })),
    );
    const [settings, setSettings] = useState<RadarSettings>(DEFAULT_SETTINGS);
    const [loading, setLoading] = useState(false);
    const [saving, setSaving] = useState(false);
    const [msg, setMsg] = useState<string | null>(null);
    const [msgIsError, setMsgIsError] = useState(false);

    const load = useCallback(async () => {
        if (!tenantId || !sessionKey) return;
        setLoading(true);
        try {
            const res = await fetch('/api/personal/proactive/anticipatory-settings', {
                headers: {
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
            });
            if (!res.ok) {
                throw new Error(`HTTP ${res.status}`);
            }
            const data = await res.json();
            if (data && data.thresholds) {
                setSettings({
                    mode: String(data.mode || 'active'),
                    thresholds: {
                        min_ambient_score: Number(data.thresholds.min_ambient_score ?? 0.45),
                        min_contextual_score: Number(data.thresholds.min_contextual_score ?? 0.65),
                        min_push_score: Number(data.thresholds.min_push_score ?? 0.8),
                    },
                });
            }
        } catch (err) {
            setMsg(err instanceof Error ? err.message : 'Error');
            setMsgIsError(true);
        } finally {
            setLoading(false);
        }
    }, [tenantId, sessionKey]);

    useEffect(() => {
        void load();
    }, [load]);

    const save = async () => {
        if (!tenantId || !sessionKey || saving) return;
        setSaving(true);
        setMsg(null);
        setMsgIsError(false);
        try {
            const res = await fetch('/api/personal/proactive/anticipatory-settings', {
                method: 'PUT',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
                body: JSON.stringify({
                    mode: settings.mode,
                    min_ambient_score: settings.thresholds.min_ambient_score,
                    min_contextual_score: settings.thresholds.min_contextual_score,
                    min_push_score: settings.thresholds.min_push_score,
                }),
            });
            if (!res.ok) {
                const err = await res.json().catch(() => ({}));
                throw new Error(err?.error || err?.message || `HTTP ${res.status}`);
            }
            const data = await res.json();
            if (data?.settings?.thresholds) {
                setSettings({
                    mode: String(data.settings.mode || settings.mode),
                    thresholds: data.settings.thresholds,
                });
            }
            setMsg(t('proactive_settings_saved'));
            setMsgIsError(false);
        } catch (err) {
            setMsg(err instanceof Error ? err.message : 'Error');
            setMsgIsError(true);
        } finally {
            setSaving(false);
        }
    };

    const setThreshold = (key: keyof RadarSettings['thresholds'], value: number) => {
        setSettings((prev) => ({ ...prev, thresholds: { ...prev.thresholds, [key]: value } }));
    };

    return (
        <div className="space-y-4">
            <div
                aria-busy={loading || saving}
                className="rounded-2xl border border-white/10 bg-black/35 p-4 space-y-4"
            >
                <div className="flex items-start gap-2.5">
                    <SlidersHorizontal
                        className="w-5 h-5 text-aegis-cyan shrink-0 mt-0.5"
                        aria-hidden="true"
                    />
                    <div className="min-w-0">
                        <div className="flex items-center gap-2">
                            <h3 className="text-sm font-semibold text-white">
                                {t('radar_settings_title')}
                            </h3>
                            {loading && (
                                <Loader2
                                    className="w-3.5 h-3.5 animate-spin text-white/65"
                                    aria-hidden="true"
                                />
                            )}
                            <span role="status" className="sr-only">
                                {loading ? t('radar_loading') : ''}
                            </span>
                        </div>
                        <p className="text-xs text-white/65 mt-0.5">
                            {t('radar_settings_desc')}
                        </p>
                    </div>
                </div>

                <div>
                    <div className="text-xs font-medium text-white/80 mb-2">
                        {t('radar_mode_label')}
                    </div>
                    <div className="grid grid-cols-1 sm:grid-cols-3 gap-2">
                        {MODES.map((mode) => {
                            const active = settings.mode === mode.id;
                            return (
                                <button
                                    key={mode.id}
                                    type="button"
                                    data-testid={`radar-mode-${mode.id}`}
                                    aria-pressed={active}
                                    onClick={() =>
                                        setSettings((prev) => ({ ...prev, mode: mode.id }))
                                    }
                                    className={`text-left px-3 py-2 rounded-lg border transition-colors ${
                                        active
                                            ? 'bg-aegis-cyan/15 border-aegis-cyan/40 text-aegis-cyan'
                                            : 'bg-white/5 border-white/10 text-white/70 hover:text-white'
                                    }`}
                                >
                                    <div className="text-xs font-medium">{t(mode.labelKey)}</div>
                                    <div className="text-[10px] text-white/65 mt-0.5">
                                        {t(mode.hintKey)}
                                    </div>
                                </button>
                            );
                        })}
                    </div>
                </div>

                <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
                    <label className="block">
                        <span className="block text-[11px] text-white/70 mb-1">
                            {t('radar_threshold_ambient')} ({settings.thresholds.min_ambient_score.toFixed(2)})
                        </span>
                        <input
                            type="range"
                            min={0.35}
                            max={0.99}
                            step={0.05}
                            value={settings.thresholds.min_ambient_score}
                            onChange={(e) => setThreshold('min_ambient_score', Number(e.target.value))}
                            className="w-full accent-cyan-400"
                        />
                    </label>
                    <label className="block">
                        <span className="block text-[11px] text-white/70 mb-1">
                            {t('radar_threshold_contextual')} ({settings.thresholds.min_contextual_score.toFixed(2)})
                        </span>
                        <input
                            type="range"
                            min={0.55}
                            max={0.99}
                            step={0.05}
                            value={settings.thresholds.min_contextual_score}
                            onChange={(e) => setThreshold('min_contextual_score', Number(e.target.value))}
                            className="w-full accent-cyan-400"
                        />
                    </label>
                    <label className="block">
                        <span className="block text-[11px] text-white/70 mb-1">
                            {t('radar_threshold_push')} ({settings.thresholds.min_push_score.toFixed(2)})
                        </span>
                        <input
                            type="range"
                            min={0.7}
                            max={0.99}
                            step={0.05}
                            value={settings.thresholds.min_push_score}
                            onChange={(e) => setThreshold('min_push_score', Number(e.target.value))}
                            className="w-full accent-cyan-400"
                        />
                    </label>
                </div>

                <div className="flex items-center justify-between gap-2">
                    <span
                        role={msgIsError ? 'alert' : 'status'}
                        aria-live="polite"
                        className={`text-[11px] ${msgIsError ? 'text-red-300' : 'text-aegis-cyan'}`}
                    >
                        {msg}
                    </span>
                    <button
                        type="button"
                        disabled={saving}
                        aria-busy={saving}
                        onClick={() => void save()}
                        className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-white/10 hover:bg-white/15 border border-white/20 text-xs font-medium text-white disabled:opacity-60"
                    >
                        {saving ? (
                            <Loader2 className="w-3.5 h-3.5 animate-spin" aria-hidden="true" />
                        ) : (
                            <Save className="w-3.5 h-3.5" aria-hidden="true" />
                        )}
                        {t('save')}
                    </button>
                </div>
            </div>

            <div className="rounded-2xl border border-white/10 bg-black/35 p-4">
                <StandingOrdersPanel />
            </div>
        </div>
    );
};
