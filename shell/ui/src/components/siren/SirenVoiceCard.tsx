import React from 'react';
import { motion } from 'framer-motion';
import {
    Check,
    Play,
    Square,
    Sparkles,
    Volume2,
    VolumeX,
    Mic,
    Activity,
} from 'lucide-react';
import {
    NEURAL_VOICES,
    ScoredVoice,
    VoiceGender,
    VOICE_STYLE_PRESETS,
} from '../../audio/naturalVoice';
import { MIC_LANGUAGES } from './constants';
import type { VoicePrefsPatch } from './types';

interface SirenVoiceCardProps {
    hideDuplicateVoiceSelector: boolean;
    voiceEnabled: boolean;
    setVoiceEnabled: (value: boolean) => void;
    voicePreset: string;
    voiceURI: string;
    voiceGender: VoiceGender;
    topVoice: ScoredVoice | undefined;
    hasNativeMaleVoice: boolean;
    isTestingVoice: boolean;
    pitch: number;
    rate: number;
    micLang: string;
    autoContinueMic: boolean;
    silenceHangoverMs: number;
    savedToast: boolean;
    availableVoices: ScoredVoice[];
    handleSelectPreset: (presetId: string) => void;
    handleUpdatePrefs: (patch: VoicePrefsPatch) => void;
    handleTestVoice: () => void;
}

const SirenVoiceCard: React.FC<SirenVoiceCardProps> = ({
    hideDuplicateVoiceSelector,
    voiceEnabled,
    setVoiceEnabled,
    voicePreset,
    voiceURI,
    voiceGender,
    topVoice,
    hasNativeMaleVoice,
    isTestingVoice,
    pitch,
    rate,
    micLang,
    autoContinueMic,
    silenceHangoverMs,
    savedToast,
    availableVoices,
    handleSelectPreset,
    handleUpdatePrefs,
    handleTestVoice,
}) => {
    return (
        <>
            {/* Tarjeta Principal: Voz Natural Simplificada */}
            <div className="glass p-6 rounded-2xl border border-white/10 shadow-2xl relative overflow-hidden space-y-6">
                {!hideDuplicateVoiceSelector && (
                    <>
                        <div className="flex flex-wrap items-center justify-between gap-4 border-b border-white/10 pb-5">
                            <div className="flex items-center gap-3.5">
                                <div className="p-3 rounded-xl bg-aegis-cyan/10 border border-aegis-cyan/30">
                                    <Sparkles className="w-6 h-6 text-aegis-cyan" />
                                </div>
                                <div>
                                    <h2 className="text-base sm:text-lg font-bold tracking-wider uppercase text-white">
                                        Tipo de Voz y Micrófono
                                    </h2>
                                    <p className="text-xs text-white/40 mt-0.5">
                                        Elegí entre voz femenina o masculina, estilo de entonación y conversación manos libres
                                    </p>
                                </div>
                            </div>

                            <button
                                type="button"
                                onClick={() => setVoiceEnabled(!voiceEnabled)}
                                className={`flex items-center gap-2.5 px-4 py-2.5 rounded-xl border text-xs font-mono font-bold uppercase tracking-wider transition-all ${
                                    voiceEnabled
                                        ? 'bg-aegis-cyan/20 border-aegis-cyan text-aegis-cyan shadow-[0_0_20px_rgba(0,242,254,0.15)]'
                                        : 'bg-white/5 border-white/10 text-white/50 hover:text-white hover:bg-white/10'
                                }`}
                            >
                                {voiceEnabled ? <Volume2 className="w-4 h-4" /> : <VolumeX className="w-4 h-4" />}
                                {voiceEnabled ? 'Voz Activada' : 'Voz Silenciada'}
                            </button>
                        </div>

                        {/* Perfiles Rápidos de Tipo de Voz (Femenina / Masculina) */}
                        <div className="space-y-2.5">
                            <label className="text-xs font-mono text-white/60 uppercase tracking-wider block">
                                Estilo y Timbre de Voz
                            </label>
                            <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-3">
                                {VOICE_STYLE_PRESETS.map((preset) => {
                                    const isSelected = voicePreset === preset.id;
                                    return (
                                        <button
                                            key={preset.id}
                                            type="button"
                                            onClick={() => handleSelectPreset(preset.id)}
                                            className={`p-3.5 rounded-xl border text-left transition-all flex flex-col justify-between gap-1.5 ${
                                                isSelected
                                                    ? 'bg-aegis-cyan/15 border-aegis-cyan text-white shadow-[0_0_20px_rgba(0,242,254,0.12)]'
                                                    : 'bg-white/[0.03] border-white/10 text-white/60 hover:bg-white/[0.06] hover:text-white'
                                            }`}
                                        >
                                            <div className="flex items-center justify-between">
                                                <span className="text-xs font-mono font-bold uppercase tracking-wide flex items-center gap-1.5">
                                                    <span className={preset.gender === 'male' ? 'text-sky-400' : 'text-amber-300'}>
                                                        {preset.gender === 'male' ? '♂' : '♀'}
                                                    </span>
                                                    {preset.label}
                                                </span>
                                                {isSelected && <Check className="w-3.5 h-3.5 text-aegis-cyan" />}
                                            </div>
                                            <p className="text-[11px] text-white/40 leading-snug">{preset.desc}</p>
                                        </button>
                                    );
                                })}
                            </div>
                        </div>

                        {/* Selector específico de Voz del Sistema + Botón Probar */}
                        <div className="space-y-2">
                            <div className="flex flex-wrap items-center justify-between gap-2">
                                <label className="text-xs font-mono text-white/60 uppercase tracking-wider">
                                    Motor de Voz Específico ({voiceGender === 'male' ? '♂ Priorizando Masculinas' : '♀ Priorizando Femeninas'})
                                </label>
                                {topVoice && !voiceURI && (
                                    <span className="text-[11px] font-mono text-aegis-cyan flex items-center gap-1">
                                        <Sparkles className="w-3 h-3" /> Activa: {topVoice.label}
                                    </span>
                                )}
                            </div>

                            <div className="flex flex-col sm:flex-row gap-3">
                                <select
                                    value={voiceURI}
                                    onChange={(e) => handleUpdatePrefs({ voiceURI: e.target.value, voicePreset: 'custom' })}
                                    className="flex-1 bg-black/50 border border-white/15 rounded-xl py-3 px-4 text-sm text-white focus:border-aegis-cyan/60 focus:outline-none transition-all cursor-pointer"
                                >
                                    <option value="">
                                        ✨ Automática ({voiceGender === 'male' ? 'Mejor voz masculina neural' : 'Mejor voz femenina neural'})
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
                                                const genderTag = item.gender === 'male' ? '♂ ' : item.gender === 'female' ? '♀ ' : '';
                                                return (
                                                    <option key={`browser:${item.voice.voiceURI}`} value={`browser:${item.voice.voiceURI}`}>
                                                        {item.isNatural ? '✨ ' : ''}
                                                        {genderTag}
                                                        {item.label} [{item.voice.lang}]
                                                    </option>
                                                );
                                            })}
                                        </optgroup>
                                    )}
                                </select>

                                <button
                                    type="button"
                                    onClick={handleTestVoice}
                                    className={`px-5 py-3 rounded-xl border font-mono text-xs font-bold uppercase tracking-wider flex items-center justify-center gap-2 transition-all shrink-0 ${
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
                                            <Play className="w-3.5 h-3.5 fill-current" /> Probar Voz
                                        </>
                                    )}
                                </button>
                            </div>

                            {voiceGender === 'male' && !hasNativeMaleVoice && (
                                <p className="text-[11px] text-amber-300/80 bg-amber-500/10 border border-amber-500/20 rounded-lg px-3 py-2">
                                    ℹ️ Tu navegador actual no reporta una voz masculina nativa instalada, por lo que aplicamos automáticamente un timbre grave (<em>pitch {pitch.toFixed(2)}</em>). Para voces masculinas neurales nativas (como <strong>Tomás - Argentina</strong> o <strong>Álvaro - España</strong>), abrí Aegis en <strong>Microsoft Edge</strong> o agregá el paquete de voz Español en Windows.
                                </p>
                            )}
                        </div>

                        {/* Sliders de Velocidad y Tono */}
                        <div className="grid grid-cols-1 sm:grid-cols-2 gap-6 pt-2">
                            <div className="bg-white/[0.03] border border-white/5 rounded-xl p-4 space-y-2">
                                <div className="flex justify-between text-xs font-mono">
                                    <span className="text-white/60 uppercase">Velocidad de lectura</span>
                                    <span className="text-aegis-cyan font-bold">{rate.toFixed(2)}x</span>
                                </div>
                                <input
                                    type="range"
                                    min="0.80"
                                    max="1.25"
                                    step="0.05"
                                    value={rate}
                                    onChange={(e) => handleUpdatePrefs({ rate: parseFloat(e.target.value), voicePreset: 'custom' })}
                                    className="w-full accent-cyan-400 cursor-pointer"
                                />
                                <div className="flex justify-between text-[10px] font-mono text-white/25">
                                    <span>Pausada (0.85x)</span>
                                    <span>Natural (1.00x)</span>
                                    <span>Rápida (1.25x)</span>
                                </div>
                            </div>

                            <div className="bg-white/[0.03] border border-white/5 rounded-xl p-4 space-y-2">
                                <div className="flex justify-between text-xs font-mono">
                                    <span className="text-white/60 uppercase">Timbre / Tono</span>
                                    <span className="text-aegis-cyan font-bold">{pitch.toFixed(2)}</span>
                                </div>
                                <input
                                    type="range"
                                    min="0.75"
                                    max="1.20"
                                    step="0.05"
                                    value={pitch}
                                    onChange={(e) => handleUpdatePrefs({ pitch: parseFloat(e.target.value), voicePreset: 'custom' })}
                                    className="w-full accent-cyan-400 cursor-pointer"
                                />
                                <div className="flex justify-between text-[10px] font-mono text-white/25">
                                    <span>Grave / Masculino (0.80)</span>
                                    <span>Neutro (1.00)</span>
                                    <span>Brillante (1.15)</span>
                                </div>
                            </div>
                        </div>
                    </>
                )}

                {/* Configuración de Micrófono y Manos Libres */}
                <div className="pt-4 border-t border-white/10 grid grid-cols-1 sm:grid-cols-2 gap-6 items-center">
                    <div className="space-y-2">
                        <label className="text-xs font-mono text-white/60 uppercase tracking-wider flex items-center gap-2">
                            <Mic className="w-3.5 h-3.5 text-aegis-cyan" /> Idioma del Micrófono
                        </label>
                        <select
                            value={micLang}
                            onChange={(e) => handleUpdatePrefs({ lang: e.target.value })}
                            className="w-full bg-black/50 border border-white/15 rounded-xl py-3 px-4 text-sm text-white focus:border-aegis-cyan/60 focus:outline-none transition-all cursor-pointer"
                        >
                            {MIC_LANGUAGES.map((l) => (
                                <option key={l.id} value={l.id}>
                                    {l.label}
                                </option>
                            ))}
                        </select>
                    </div>

                    <div className="bg-white/[0.03] border border-white/10 rounded-xl p-4 flex items-center justify-between gap-4">
                        <div>
                            <p className="text-xs font-mono font-bold uppercase text-white">
                                Conversación Continua (Manos Libres)
                            </p>
                            <p className="text-[11px] text-white/40 mt-0.5">
                                Reactiva el micrófono automáticamente cuando el asistente termina de hablar.
                            </p>
                        </div>
                        <button
                            type="button"
                            onClick={() => handleUpdatePrefs({ autoContinueMic: !autoContinueMic })}
                            className={`px-3.5 py-2 rounded-lg font-mono text-xs font-bold uppercase transition-all shrink-0 ${
                                autoContinueMic
                                    ? 'bg-green-500/20 border border-green-500/40 text-green-300'
                                    : 'bg-white/5 border border-white/10 text-white/40 hover:text-white'
                            }`}
                        >
                            {autoContinueMic ? 'Activo' : 'Inactivo'}
                        </button>
                    </div>
                </div>

                {/* Tolerancia a pausas para respirar */}
                <div className="pt-4 border-t border-white/10 space-y-2">
                    <label className="text-xs font-mono text-white/60 uppercase tracking-wider flex items-center gap-2">
                        <Activity className="w-3.5 h-3.5 text-aegis-cyan" /> Tolerancia a Pausas / Respiración al Hablar
                    </label>
                    <div className="grid grid-cols-3 gap-2">
                        {[
                            { ms: 1600, label: 'Ágil (1.6s)' },
                            { ms: 2400, label: 'Natural (2.4s)' },
                            { ms: 3400, label: 'Pensativo (3.4s)' },
                        ].map((opt) => (
                            <button
                                key={opt.ms}
                                type="button"
                                onClick={() => handleUpdatePrefs({ silenceHangoverMs: opt.ms })}
                                className={`py-2 px-3 rounded-xl border text-xs font-mono transition-all ${
                                    silenceHangoverMs === opt.ms
                                        ? 'bg-aegis-cyan/15 border-aegis-cyan/50 text-white font-bold'
                                        : 'bg-white/[0.02] border-white/10 text-white/50 hover:text-white'
                                }`}
                            >
                                {opt.label}
                            </button>
                        ))}
                    </div>
                    <p className="text-[11px] text-white/35">
                        Evita cortes cuando respirás o pensás a mitad de una frase.
                    </p>
                </div>

                {savedToast && (
                    <motion.div
                        initial={{ opacity: 0, y: 4 }}
                        animate={{ opacity: 1, y: 0 }}
                        className="bg-green-500/10 border border-green-500/30 p-3 rounded-xl flex items-center gap-2.5 text-xs font-mono text-green-400"
                    >
                        <Check className="w-4 h-4" /> Preferencias de voz actualizadas.
                    </motion.div>
                )}
            </div>
        </>
    );
};

export default SirenVoiceCard;
