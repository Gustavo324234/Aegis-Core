import React, { useState, useEffect, useCallback, useRef } from 'react';
import { motion } from 'framer-motion';
import { Save, Check, Loader2, Play, Square, Upload, ChevronDown, ChevronUp, Mic } from 'lucide-react';
import { useAegisStore } from '../../store/useAegisStore';
import { useTranslation } from '../../i18n';
import SirenConfigTab from '../SirenConfigTab';
import { AssistantAvatar } from '../AssistantAvatar';
import { AVATAR_PRESETS } from '../../constants/avatarPresets';
import {
    NEURAL_VOICES,
    VOICE_STYLE_PRESETS,
    loadVoicePrefs,
    saveVoicePrefs,
    speakNaturalText,
    stopSpeaking,
    getScoredVoices,
    ScoredVoice,
    VoiceGender,
    UserGender,
} from '../../audio/naturalVoice';
import { detectPersonaTone } from '../../audio/wakePhrases';
import {
    PersonaData,
    parsePersonaString,
    composePersonaString,
    PERSONALITY_CHIPS,
} from './personaUtils';

export const AssistantProfileTab: React.FC<{ tenantId: string; sessionKey: string }> = ({ tenantId, sessionKey }) => {
    const { t, lang } = useTranslation();
    const fetchAgentName = useAegisStore((s) => s.fetchAgentName);
    const wakePhrase = useAegisStore((s) => s.wakePhrase);
    const [persona, setPersona] = useState<PersonaData>({ prompt: '', name: '' });
    const [isLoading, setIsLoading] = useState(true);
    const [isSaving, setIsSaving] = useState(false);
    const [showMicAdvanced, setShowMicAdvanced] = useState(false);
    const [message, setMessage] = useState<{ type: 'success' | 'error'; text: string } | null>(null);

    // Estado de Avatar y Tipo de Voz
    const initialPrefs = loadVoicePrefs();
    const [avatarId, setAvatarId] = useState<string>(initialPrefs.avatarId || 'orb-cyan');
    const [customAvatarUrl, setCustomAvatarUrl] = useState<string>(initialPrefs.customAvatarUrl || '');
    const [voicePreset, setVoicePreset] = useState<string>(initialPrefs.voicePreset || 'female-warm');
    const [voiceGender, setVoiceGender] = useState<VoiceGender>(initialPrefs.voiceGender || 'female');
    const [userGender, setUserGender] = useState<UserGender>(initialPrefs.userGender || 'neutral');
    const [voiceURI, setVoiceURI] = useState<string>(initialPrefs.voiceURI || '');
    const [availableVoices, setAvailableVoices] = useState<ScoredVoice[]>([]);
    const [isTestingVoice, setIsTestingVoice] = useState(false);
    const avatarInputRef = useRef<HTMLInputElement>(null);

    const refreshVoices = useCallback((genderOverride?: VoiceGender) => {
        const g = genderOverride ?? loadVoicePrefs().voiceGender ?? 'female';
        setAvailableVoices(getScoredVoices('es', g));
    }, []);

    useEffect(() => {
        refreshVoices(voiceGender);
        if (typeof window !== 'undefined' && window.speechSynthesis) {
            window.speechSynthesis.onvoiceschanged = () => refreshVoices();
        }
        return () => {
            if (typeof window !== 'undefined' && window.speechSynthesis) {
                window.speechSynthesis.onvoiceschanged = null;
            }
        };
    }, [refreshVoices, voiceGender]);

    const getHeaders = useCallback(() => ({
        'Content-Type': 'application/json',
        'x-citadel-tenant': tenantId,
        'x-citadel-key': sessionKey,
    }), [tenantId, sessionKey]);

    useEffect(() => {
        const fetchPersona = async () => {
            try {
                const res = await fetch('/api/persona', { headers: getHeaders() });
                if (res.ok) {
                    const data = await res.json();
                    const parsed = parsePersonaString(data.persona || '');
                    setPersona(parsed);
                    if (parsed.prompt.trim()) {
                        saveVoicePrefs({ personaTone: detectPersonaTone(parsed.prompt) });
                    }
                }
            } catch (err) {
                console.error('Fetch persona error:', err);
            } finally {
                setIsLoading(false);
            }
        };
        fetchPersona();
    }, [getHeaders]);

    const handleSelectAvatar = (id: string) => {
        setAvatarId(id);
        saveVoicePrefs({ avatarId: id });
    };

    const handleCustomAvatarUpload = (e: React.ChangeEvent<HTMLInputElement>) => {
        const file = e.target.files?.[0];
        if (!file) return;
        const reader = new FileReader();
        reader.onload = () => {
            const img = new Image();
            img.onload = () => {
                const canvas = document.createElement('canvas');
                const maxDim = 160;
                canvas.width = maxDim;
                canvas.height = maxDim;
                const ctx = canvas.getContext('2d');
                if (ctx) {
                    const minSide = Math.min(img.width, img.height);
                    const sx = (img.width - minSide) / 2;
                    const sy = (img.height - minSide) / 2;
                    ctx.drawImage(img, sx, sy, minSide, minSide, 0, 0, maxDim, maxDim);
                    const dataUrl = canvas.toDataURL('image/webp', 0.85);
                    setCustomAvatarUrl(dataUrl);
                    setAvatarId('custom');
                    saveVoicePrefs({ avatarId: 'custom', customAvatarUrl: dataUrl });
                }
            };
            img.src = reader.result as string;
        };
        reader.readAsDataURL(file);
        if (avatarInputRef.current) avatarInputRef.current.value = '';
    };

    const handleSelectVoicePreset = (presetId: string) => {
        const found = VOICE_STYLE_PRESETS.find((p) => p.id === presetId);
        if (!found) return;
        const next = saveVoicePrefs({
            voicePreset: found.id,
            voiceGender: found.gender,
            voiceURI: '',
            rate: found.rate,
            pitch: found.pitch,
        });
        setVoicePreset(next.voicePreset);
        setVoiceGender(next.voiceGender);
        setVoiceURI(next.voiceURI);
        refreshVoices(next.voiceGender);
    };

    const handleSelectSpecificVoice = (uri: string) => {
        const next = saveVoicePrefs({ voiceURI: uri, voicePreset: 'custom' });
        setVoiceURI(next.voiceURI);
        setVoicePreset(next.voicePreset);
    };

    const handleTestAssistantVoice = () => {
        if (isTestingVoice) {
            stopSpeaking();
            setIsTestingVoice(false);
            return;
        }
        setIsTestingVoice(true);
        const displayName = persona.name.trim() || 'tu asistente';
        const sample =
            voiceGender === 'male'
                ? `Hola, soy ${displayName}. Así suena mi voz masculina configurada para acompañarte todos los días.`
                : `Hola, soy ${displayName}. Así suena mi voz natural configurada para acompañarte todos los días.`;
        speakNaturalText(sample, () => setIsTestingVoice(false));
    };

    const handleSave = async () => {
        setIsSaving(true);
        setMessage(null);
        try {
            const res = await fetch('/api/persona', {
                method: 'POST',
                headers: getHeaders(),
                body: JSON.stringify({ persona: composePersonaString(persona) }),
            });
            if (res.ok) {
                saveVoicePrefs({
                    userGender,
                    personaTone: detectPersonaTone(persona.prompt),
                });
                await fetchAgentName();
                setMessage({ type: 'success', text: '¡Personalización del asistente guardada!' });
            } else {
                const err = await res.json();
                setMessage({ type: 'error', text: err.detail || t('persona_save_error') });
            }
        } catch {
            setMessage({ type: 'error', text: t('persona_save_error') });
        } finally {
            setIsSaving(false);
        }
    };

    const handleReset = async () => {
        setIsSaving(true);
        setMessage(null);
        try {
            const res = await fetch('/api/persona', {
                method: 'DELETE',
                headers: getHeaders(),
            });
            if (res.ok) {
                setPersona({ prompt: '', name: '' });
                await fetchAgentName();
                setMessage({ type: 'success', text: t('persona_reset') });
            } else {
                setMessage({ type: 'error', text: t('persona_save_error') });
            }
        } catch {
            setMessage({ type: 'error', text: t('persona_save_error') });
        } finally {
            setIsSaving(false);
        }
    };

    if (isLoading) {
        return (
            <div className="flex items-center justify-center py-12">
                <Loader2 className="w-6 h-6 text-aegis-cyan animate-spin" />
            </div>
        );
    }

    const activePresetObj = VOICE_STYLE_PRESETS.find((p) => p.id === voicePreset);

    return (
        <div className="space-y-6">
            {/* Tarjeta de Vista Previa del Asistente */}
            <div className="p-4 sm:p-5 bg-gradient-to-r from-aegis-cyan/10 via-white/[0.03] to-purple-500/10 border border-white/15 rounded-2xl flex flex-wrap items-center justify-between gap-4">
                <div className="flex items-center gap-4">
                    <AssistantAvatar avatarId={avatarId} customAvatarUrl={customAvatarUrl} size="lg" />
                    <div>
                        <div className="flex items-center gap-2">
                            <h4 className="text-base font-bold text-white tracking-wide">
                                {persona.name.trim() || 'Aegis'}
                            </h4>
                            <span className="px-2 py-0.5 rounded-full text-[10px] font-mono bg-aegis-cyan/15 text-aegis-cyan border border-aegis-cyan/30">
                                {voiceGender === 'male' ? '♂ Voz Masculina' : '♀ Voz Femenina'}
                            </span>
                        </div>
                        <p className="text-xs text-white/50 mt-0.5 line-clamp-1">
                            {persona.prompt.trim() || 'Personalizá su nombre, avatar, timbre de voz y carácter'}
                        </p>
                    </div>
                </div>

                <button
                    type="button"
                    onClick={handleTestAssistantVoice}
                    className={`px-4 py-2.5 rounded-xl border font-mono text-xs font-bold uppercase tracking-wider flex items-center gap-2 transition-all ${
                        isTestingVoice
                            ? 'bg-red-500/20 border-red-500/40 text-red-300'
                            : 'bg-aegis-cyan/15 hover:bg-aegis-cyan/25 border-aegis-cyan/40 text-aegis-cyan'
                    }`}
                >
                    {isTestingVoice ? (
                        <>
                            <Square className="w-3.5 h-3.5 fill-current" /> Detener
                        </>
                    ) : (
                        <>
                            <Play className="w-3.5 h-3.5 fill-current" /> Escuchar Voz
                        </>
                    )}
                </button>
            </div>

            {/* 1. Nombre del Asistente */}
            <div>
                <label className="text-[11px] font-mono text-white/60 uppercase tracking-wider block mb-2">
                    1. Nombre del Asistente
                </label>
                <input
                    type="text"
                    value={persona.name || ''}
                    onChange={(e) => setPersona({ ...persona, name: e.target.value })}
                    placeholder="Ej. Aegis, Orion, Atlas, Nova..."
                    className="w-full bg-black/50 border border-white/15 rounded-xl py-2.5 px-4 text-sm text-white focus:border-aegis-cyan/60 focus:outline-none transition-all placeholder:text-white/25"
                />
            </div>

            {/* 2. Selector de Avatar */}
            <div className="space-y-2.5">
                <div className="flex items-center justify-between">
                    <label className="text-[11px] font-mono text-white/60 uppercase tracking-wider">
                        2. Avatar del Asistente
                    </label>
                    <input
                        ref={avatarInputRef}
                        type="file"
                        accept="image/*"
                        onChange={handleCustomAvatarUpload}
                        className="hidden"
                    />
                    <button
                        type="button"
                        onClick={() => avatarInputRef.current?.click()}
                        className="text-[11px] font-mono text-aegis-cyan hover:underline flex items-center gap-1.5"
                    >
                        <Upload className="w-3.5 h-3.5" /> Subir imagen propia
                    </button>
                </div>

                <div className="grid grid-cols-2 sm:grid-cols-3 gap-2.5">
                    {AVATAR_PRESETS.map((preset) => {
                        const selected = avatarId === preset.id;
                        return (
                            <button
                                key={preset.id}
                                type="button"
                                onClick={() => handleSelectAvatar(preset.id)}
                                className={`p-3 rounded-xl border text-left transition-all flex items-center gap-3 ${
                                    selected
                                        ? 'bg-white/10 border-aegis-cyan shadow-[0_0_15px_rgba(0,242,254,0.15)]'
                                        : 'bg-white/[0.02] border-white/10 hover:bg-white/[0.06]'
                                }`}
                            >
                                <AssistantAvatar avatarId={preset.id} size="sm" />
                                <div className="min-w-0 flex-1">
                                    <p className="text-xs font-mono font-bold text-white truncate">{preset.name}</p>
                                    <p className="text-[10px] text-white/40 truncate">{preset.desc}</p>
                                </div>
                            </button>
                        );
                    })}
                    {customAvatarUrl && (
                        <button
                            type="button"
                            onClick={() => handleSelectAvatar('custom')}
                            className={`p-3 rounded-xl border text-left transition-all flex items-center gap-3 ${
                                avatarId === 'custom'
                                    ? 'bg-white/10 border-aegis-cyan shadow-[0_0_15px_rgba(0,242,254,0.15)]'
                                    : 'bg-white/[0.02] border-white/10 hover:bg-white/[0.06]'
                            }`}
                        >
                            <AssistantAvatar avatarId="custom" customAvatarUrl={customAvatarUrl} size="sm" />
                            <div className="min-w-0 flex-1">
                                <p className="text-xs font-mono font-bold text-white truncate">Mi Imagen</p>
                                <p className="text-[10px] text-white/40 truncate">Avatar personalizado</p>
                            </div>
                        </button>
                    )}
                </div>
            </div>

            {/* 3. Tipo de Voz (Femenina / Masculina) */}
            <div className="space-y-2.5">
                <div className="flex items-center justify-between">
                    <label className="text-[11px] font-mono text-white/60 uppercase tracking-wider">
                        3. Tipo de Voz (Femenina / Masculina)
                    </label>
                    {activePresetObj && (
                        <span className="text-[11px] font-mono text-aegis-cyan">
                            {activePresetObj.label}
                        </span>
                    )}
                </div>

                <div className="grid grid-cols-2 sm:grid-cols-4 gap-2.5">
                    {VOICE_STYLE_PRESETS.map((preset) => {
                        const isSelected = voicePreset === preset.id;
                        return (
                            <button
                                key={preset.id}
                                type="button"
                                onClick={() => handleSelectVoicePreset(preset.id)}
                                className={`p-3 rounded-xl border text-left transition-all flex flex-col gap-1 ${
                                    isSelected
                                        ? 'bg-aegis-cyan/15 border-aegis-cyan text-white'
                                        : 'bg-white/[0.02] border-white/10 text-white/60 hover:bg-white/[0.06] hover:text-white'
                                }`}
                            >
                                <span className="text-xs font-mono font-bold flex items-center gap-1">
                                    <span className={preset.gender === 'male' ? 'text-sky-400' : 'text-amber-300'}>
                                        {preset.gender === 'male' ? '♂' : '♀'}
                                    </span>
                                    {preset.label}
                                </span>
                                <span className="text-[10px] text-white/40 leading-tight">{preset.desc}</span>
                            </button>
                        );
                    })}
                </div>

                <div className="pt-1">
                    <select
                        value={voiceURI}
                        onChange={(e) => handleSelectSpecificVoice(e.target.value)}
                        className="w-full bg-black/50 border border-white/15 rounded-xl py-2.5 px-3 text-xs text-white/80 focus:border-aegis-cyan/60 focus:outline-none cursor-pointer"
                    >
                        <option value="">
                            ✨ Selección automática ({voiceGender === 'male' ? 'Mejor voz masculina neural' : 'Mejor voz femenina neural'})
                        </option>
                        <optgroup label="✨ Voces Neurales Naturales (Todos los navegadores)">
                            {[...NEURAL_VOICES]
                                .sort((a, b) => (a.gender === voiceGender ? -1 : 1) - (b.gender === voiceGender ? -1 : 1))
                                .map((v) => (
                                    <option key={v.id} value={v.id}>
                                        ✨ {v.gender === 'male' ? '♂ ' : '♀ '}{v.name} — {v.region} [{v.lang}]
                                    </option>
                                ))}
                        </optgroup>
                        {availableVoices.length > 0 && (
                            <optgroup label="Voces locales del navegador (Respaldo offline)">
                                {availableVoices.map((item) => {
                                    const gTag = item.gender === 'male' ? '♂ ' : item.gender === 'female' ? '♀ ' : '';
                                    return (
                                        <option key={`browser:${item.voice.voiceURI}`} value={`browser:${item.voice.voiceURI}`}>
                                            {item.isNatural ? '✨ ' : ''}
                                            {gTag}
                                            {item.label} [{item.voice.lang}]
                                        </option>
                                    );
                                })}
                            </optgroup>
                        )}
                    </select>
                </div>
            </div>

            {/* 4. Personalidad */}
            <div className="space-y-2.5">
                <div className="flex justify-between items-center">
                    <label className="text-[11px] font-mono text-white/60 uppercase tracking-wider">
                        4. Personalidad y Estilo de Respuesta
                    </label>
                    <span className="text-[10px] font-mono text-white/25">
                        {persona.prompt.length} / 4000
                    </span>
                </div>

                <div className="flex flex-wrap gap-1.5">
                    {PERSONALITY_CHIPS.map((chip) => (
                        <button
                            key={chip.label}
                            type="button"
                            onClick={() => setPersona({ ...persona, prompt: chip.prompt })}
                            className="px-2.5 py-1 rounded-lg bg-white/5 hover:bg-aegis-cyan/15 border border-white/10 hover:border-aegis-cyan/40 text-[11px] text-white/70 hover:text-aegis-cyan transition-all"
                        >
                            + {chip.label}
                        </button>
                    ))}
                </div>

                <textarea
                    value={persona.prompt}
                    onChange={(e) => setPersona({ ...persona, prompt: e.target.value.slice(0, 4000) })}
                    placeholder="Describí cómo querés que te hable y se comporte tu asistente..."
                    rows={4}
                    className="w-full bg-black/50 border border-white/15 rounded-xl py-3 px-4 text-sm text-white focus:border-aegis-cyan/60 focus:outline-none transition-all placeholder:text-white/25 resize-none"
                />

                <div className="pt-1">
                    <label className="text-[11px] font-mono text-white/60 uppercase tracking-wider block mb-2">
                        ¿Cómo querés que te trate en respuestas rápidas por voz?
                    </label>
                    <div className="grid grid-cols-3 gap-2">
                        {([
                            { id: 'male', label: 'Señor' },
                            { id: 'female', label: 'Señora' },
                            { id: 'neutral', label: 'Neutro' },
                        ] as const).map((opt) => {
                            const selected = userGender === opt.id;
                            return (
                                <button
                                    key={opt.id}
                                    type="button"
                                    onClick={() => {
                                        setUserGender(opt.id);
                                        saveVoicePrefs({ userGender: opt.id });
                                    }}
                                    className={`py-2 px-3 rounded-xl border text-xs font-mono transition-all ${
                                        selected
                                            ? 'bg-aegis-cyan/15 border-aegis-cyan text-aegis-cyan font-bold'
                                            : 'bg-white/[0.02] border-white/10 text-white/70 hover:bg-white/[0.06]'
                                    }`}
                                >
                                    {opt.label}
                                </button>
                            );
                        })}
                    </div>
                </div>
            </div>

            {message && (
                <motion.div
                    initial={{ opacity: 0 }}
                    animate={{ opacity: 1 }}
                    className={`p-3 rounded-xl flex items-center gap-2 text-xs font-mono ${
                        message.type === 'success'
                            ? 'bg-green-500/10 border border-green-500/30 text-green-400'
                            : 'bg-red-500/10 border border-red-500/30 text-red-400'
                    }`}
                >
                    {message.type === 'success' && <Check className="w-4 h-4" />}
                    {message.text}
                </motion.div>
            )}

            <div className="flex gap-3 pt-3 border-t border-white/10">
                <button
                    onClick={handleReset}
                    disabled={isSaving || (!persona.prompt && !persona.name)}
                    className="px-4 py-2.5 border border-white/10 rounded-xl text-[10px] font-mono text-white/40 hover:text-white hover:bg-white/5 transition-colors uppercase tracking-widest disabled:opacity-30"
                >
                    Restablecer
                </button>
                <button
                    onClick={handleSave}
                    disabled={isSaving}
                    className="flex-1 flex items-center justify-center gap-2 bg-aegis-cyan/20 border border-aegis-cyan/40 rounded-xl py-3 text-xs font-mono font-bold text-aegis-cyan hover:bg-aegis-cyan/30 transition-colors uppercase tracking-widest disabled:opacity-50"
                >
                    {isSaving ? <Loader2 className="w-4 h-4 animate-spin" /> : <Save className="w-4 h-4" />}
                    Guardar Personalización
                </button>
            </div>

            {/* Micrófono, Wake-Word y Biometría (integrados en un único lugar) */}
            <div className="pt-2 border-t border-white/10">
                <button
                    type="button"
                    onClick={() => setShowMicAdvanced((v) => !v)}
                    className="w-full p-4 rounded-xl bg-white/[0.03] hover:bg-white/[0.06] border border-white/10 flex items-center justify-between text-left transition-colors"
                >
                    <div className="flex items-center gap-3">
                        <Mic className="w-4 h-4 text-aegis-cyan shrink-0" />
                        <div>
                            <div className="text-xs font-mono font-bold uppercase tracking-wider text-white">
                                Micrófono, palabra de activación y biometría
                            </div>
                            <div className="text-[11px] text-white/45">
                                Frase &ldquo;{wakePhrase?.trim() || (lang === 'en' ? `Hey ${persona.name.trim() || 'Aegis'}` : `${persona.name.trim() || 'Aegis'} escuchame`)}&rdquo;, manos libres y reconocimiento de tu voz
                            </div>
                        </div>
                    </div>
                    {showMicAdvanced ? <ChevronUp className="w-4 h-4 text-white/50" /> : <ChevronDown className="w-4 h-4 text-white/50" />}
                </button>
                {showMicAdvanced && (
                    <div className="mt-4">
                        <SirenConfigTab hideDuplicateVoiceSelector />
                    </div>
                )}
            </div>
        </div>
    );
};

