import React from 'react';
import {
    Mic,
    Check,
    ShieldCheck,
    UserPlus,
    Trash2,
    Wand2,
    Download,
    Power,
    Key,
} from 'lucide-react';
import type { EnrolledProfile } from './types';

interface SirenActivationCardProps {
    tenantId: string | null;
    daemonConnected: boolean;
    sttReady: boolean;
    alwaysOnEnabled: boolean;
    togglingAlwaysOn: boolean;
    downloadingInstaller: boolean;
    inlineGroqKey: string;
    savingGroqKey: boolean;
    savingWakePhrase: boolean;
    wakePhraseInput: string;
    agentName: string;
    isInsecureBrowserHttp: boolean;
    gateEnabled: boolean;
    enrollLabel: string;
    isEnrolling: boolean;
    isTestingSpeaker: boolean;
    isSavingVoice: boolean;
    activeSampleIdx: number | null;
    recordedSamples: (string | null)[];
    samplePrompts: string[];
    recordedCount: number;
    enrollLevel: number;
    biometricStatusMsg: string | null;
    enrolledProfiles: EnrolledProfile[];
    setInlineGroqKey: (value: string) => void;
    setWakePhraseInput: (value: string) => void;
    setEnrollLabel: (value: string) => void;
    handleToggleAlwaysOn: () => void;
    handleDownloadPcActivator: () => void;
    handleSaveInlineGroqKey: (e: React.FormEvent) => void;
    handleSaveWakePhrase: (phraseOverride?: string) => void;
    handleToggleGate: () => void;
    handleRecordAllThreeGuided: () => void;
    handleTestSpeakerRecognition: () => void;
    handleRecordSingleSample: (idx: number) => void;
    handleSubmitRecordedSamples: () => void;
    handleDeleteEnrolledVoice: (id: string) => void;
}

const SirenActivationCard: React.FC<SirenActivationCardProps> = ({
    tenantId,
    daemonConnected,
    sttReady,
    alwaysOnEnabled,
    togglingAlwaysOn,
    downloadingInstaller,
    inlineGroqKey,
    savingGroqKey,
    savingWakePhrase,
    wakePhraseInput,
    agentName,
    isInsecureBrowserHttp,
    gateEnabled,
    enrollLabel,
    isEnrolling,
    isTestingSpeaker,
    isSavingVoice,
    activeSampleIdx,
    recordedSamples,
    samplePrompts,
    recordedCount,
    enrollLevel,
    biometricStatusMsg,
    enrolledProfiles,
    setInlineGroqKey,
    setWakePhraseInput,
    setEnrollLabel,
    handleToggleAlwaysOn,
    handleDownloadPcActivator,
    handleSaveInlineGroqKey,
    handleSaveWakePhrase,
    handleToggleGate,
    handleRecordAllThreeGuided,
    handleTestSpeakerRecognition,
    handleRecordSingleSample,
    handleSubmitRecordedSamples,
    handleDeleteEnrolledVoice,
}) => {
    return (
        <>
            {/* Tarjeta Principal 1: Activación en Tenant, Frase Personalizada y Muestras de Voz */}
            <div className="glass p-6 rounded-2xl border border-amber-500/25 shadow-2xl space-y-5">
                <div className="flex flex-wrap items-center justify-between gap-3 border-b border-white/10 pb-4">
                    <div className="flex items-center gap-3">
                        <div className="w-10 h-10 rounded-xl bg-amber-500/15 border border-amber-500/30 flex items-center justify-center">
                            <ShieldCheck className="w-5 h-5 text-amber-400" />
                        </div>
                        <div>
                            <h3 className="text-sm font-mono font-bold uppercase tracking-wider text-white">
                                Activación por Voz y Reconocimiento ({tenantId || 'tenant'})
                            </h3>
                            <p className="text-xs text-white/45 flex flex-wrap items-center gap-2 mt-0.5">
                                <span className={daemonConnected ? 'text-green-400' : 'text-white/45'}>
                                    {daemonConnected ? '● Activo en 2do plano en PC' : '○ PC en 2do plano aún no conectada'}
                                </span>
                                <span>·</span>
                                <span>{sttReady ? '✓ Transcripción lista' : '⚠️ Falta clave gratuita de Groq'}</span>
                            </p>
                        </div>
                    </div>

                    <div className="flex flex-wrap items-center gap-2">
                        <button
                            type="button"
                            onClick={handleToggleAlwaysOn}
                            disabled={togglingAlwaysOn}
                            className={`px-3.5 py-2 rounded-xl font-mono text-xs font-bold uppercase transition-all border flex items-center gap-1.5 ${
                                alwaysOnEnabled
                                    ? 'bg-green-500/15 border-green-500/40 text-green-300'
                                    : 'bg-white/5 border-white/10 text-white/50 hover:text-white'
                            }`}
                        >
                            <Power className="w-3.5 h-3.5" />
                            {alwaysOnEnabled ? 'Escucha Activada' : 'Escucha Pausada'}
                        </button>

                        <button
                            type="button"
                            onClick={handleDownloadPcActivator}
                            disabled={downloadingInstaller}
                            className="px-3.5 py-2 rounded-xl font-mono text-xs font-bold uppercase transition-all border bg-aegis-cyan/15 hover:bg-aegis-cyan/25 border-aegis-cyan/40 text-aegis-cyan flex items-center gap-1.5 disabled:opacity-50"
                        >
                            <Download className="w-3.5 h-3.5" />
                            {downloadingInstaller ? 'Preparando...' : 'Activar en esta PC (1 clic)'}
                        </button>
                    </div>
                </div>

                {/* Paso rápido STT si todavía no hay key de Groq */}
                {!sttReady && (
                    <form
                        onSubmit={handleSaveInlineGroqKey}
                        className="bg-amber-500/10 border border-amber-500/25 rounded-xl p-4 space-y-2.5"
                    >
                        <div className="flex items-center gap-2 text-xs font-mono font-bold text-amber-200">
                            <Key className="w-4 h-4 text-amber-400 shrink-0" />
                            Falta activar la transcripción de voz (Groq Whisper gratis)
                        </div>
                        <p className="text-[11px] text-white/60">
                            Pegá una API key gratuita de Groq (`gsk_...`) para que Aegis entienda tu voz desde esta PC y desde la app:
                        </p>
                        <div className="flex flex-col sm:flex-row gap-2">
                            <input
                                type="password"
                                value={inlineGroqKey}
                                onChange={(e) => setInlineGroqKey(e.target.value)}
                                placeholder="gsk_..."
                                className="flex-1 bg-black/50 border border-white/15 rounded-xl py-2 px-3 text-xs font-mono text-white focus:border-amber-400/60 focus:outline-none"
                            />
                            <button
                                type="submit"
                                disabled={savingGroqKey || !inlineGroqKey.trim()}
                                className="px-4 py-2 rounded-xl bg-amber-500/25 hover:bg-amber-500/35 border border-amber-500/40 text-xs font-mono font-bold text-amber-100 uppercase disabled:opacity-40"
                            >
                                {savingGroqKey ? 'Guardando...' : 'Activar Groq'}
                            </button>
                        </div>
                    </form>
                )}

                {/* Frase de activación personalizable */}
                <div className="space-y-2">
                    <div className="flex flex-col sm:flex-row gap-3 items-stretch sm:items-end">
                        <div className="flex-1 space-y-1.5">
                            <label className="text-[11px] font-mono text-white/60 uppercase flex items-center gap-1.5">
                                <Wand2 className="w-3.5 h-3.5 text-amber-400" /> Frase para activar al asistente
                            </label>
                            <input
                                type="text"
                                maxLength={60}
                                value={wakePhraseInput}
                                onChange={(e) => setWakePhraseInput(e.target.value)}
                                placeholder={`${agentName} escuchame`}
                                className="w-full bg-black/50 border border-white/15 rounded-xl py-2.5 px-3 text-sm text-white focus:border-amber-400/60 focus:outline-none"
                            />
                        </div>
                        <button
                            type="button"
                            onClick={() => handleSaveWakePhrase()}
                            disabled={savingWakePhrase || !wakePhraseInput.trim()}
                            className="px-4 py-2.5 rounded-xl bg-amber-500/20 hover:bg-amber-500/30 border border-amber-500/40 text-xs font-mono font-bold text-amber-200 uppercase disabled:opacity-40"
                        >
                            {savingWakePhrase ? 'Guardando...' : 'Guardar Frase'}
                        </button>
                    </div>
                    <div className="flex flex-wrap gap-1.5">
                        {[
                            `${agentName} escuchame`,
                            `Oye ${agentName}`,
                            `Hola ${agentName}`,
                            'Che asistente',
                        ].map((preset) => (
                            <button
                                key={preset}
                                type="button"
                                onClick={() => handleSaveWakePhrase(preset)}
                                className={`px-2.5 py-1 rounded-lg border text-[11px] font-mono transition-colors ${
                                    wakePhraseInput.trim().toLowerCase() === preset.toLowerCase()
                                        ? 'bg-amber-500/20 border-amber-500/40 text-amber-200'
                                        : 'bg-white/[0.03] border-white/10 text-white/50 hover:text-white'
                                }`}
                            >
                                &ldquo;{preset}&rdquo;
                            </button>
                        ))}
                    </div>
                </div>

                {/* Muestras de reconocimiento vocal del tenant */}
                <div className="bg-black/30 border border-white/10 rounded-xl p-4 space-y-3">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                        <span className="text-xs font-mono font-bold uppercase text-white/80">
                            Muestras de Reconocimiento de Voz
                        </span>
                        <button
                            type="button"
                            onClick={handleToggleGate}
                            className={`px-3 py-1.5 rounded-lg font-mono text-[11px] font-bold uppercase transition-all border ${
                                gateEnabled
                                    ? 'bg-green-500/15 border-green-500/40 text-green-300'
                                    : 'bg-white/5 border-white/10 text-white/40'
                            }`}
                        >
                            {gateEnabled ? '🔒 Solo Voces Registradas' : '🔓 Responder a Cualquier Voz'}
                        </button>
                    </div>

                    {isInsecureBrowserHttp && (
                        <p className="text-[11px] text-amber-300/90 bg-amber-500/10 border border-amber-500/20 rounded-lg px-3 py-2">
                            ℹ️ Estás entrando por IP en HTTP. Para grabar muestras desde este navegador abrí{' '}
                            <strong className="font-mono">http://localhost:8000</strong> en esta PC (o grabalas desde la app del celular).
                        </p>
                    )}

                    <div className="flex flex-col sm:flex-row gap-2.5 items-stretch sm:items-center">
                        <input
                            type="text"
                            value={enrollLabel}
                            onChange={(e) => setEnrollLabel(e.target.value)}
                            placeholder="Nombre de la voz (ej: Mi voz, Voz Celular)"
                            className="flex-1 bg-black/50 border border-white/15 rounded-xl py-2 px-3 text-xs text-white focus:border-aegis-cyan/60 focus:outline-none"
                        />
                        <button
                            type="button"
                            onClick={handleRecordAllThreeGuided}
                            disabled={isEnrolling || isTestingSpeaker || isSavingVoice || !enrollLabel.trim()}
                            className="px-4 py-2 rounded-xl bg-aegis-cyan/20 hover:bg-aegis-cyan/30 border border-aegis-cyan/40 text-xs font-mono font-bold text-aegis-cyan flex items-center justify-center gap-2 disabled:opacity-40"
                        >
                            <UserPlus className="w-3.5 h-3.5" />
                            {isEnrolling && activeSampleIdx !== null
                                ? `Grabando ${activeSampleIdx + 1}/3...`
                                : isSavingVoice
                                ? 'Guardando...'
                                : 'Grabar 3 guiadas'}
                        </button>
                        <button
                            type="button"
                            onClick={handleTestSpeakerRecognition}
                            disabled={isEnrolling || isTestingSpeaker || isSavingVoice}
                            className="px-3.5 py-2 rounded-xl bg-white/10 hover:bg-white/15 border border-white/15 text-xs font-mono text-white disabled:opacity-40"
                        >
                            {isTestingSpeaker ? 'Escuchando 3s...' : 'Probar Mi Voz'}
                        </button>
                    </div>

                    {/* Botones individuales por muestra */}
                    <div className="grid grid-cols-1 sm:grid-cols-3 gap-2">
                        {[0, 1, 2].map((idx) => {
                            const hasSample = !!recordedSamples[idx];
                            const isRecThis = isEnrolling && activeSampleIdx === idx;
                            return (
                                <button
                                    key={idx}
                                    type="button"
                                    onClick={() => handleRecordSingleSample(idx)}
                                    disabled={isEnrolling || isTestingSpeaker || isSavingVoice}
                                    className={`p-2.5 rounded-xl border text-left transition-all ${
                                        isRecThis
                                            ? 'bg-red-500/20 border-red-400 text-red-200 animate-pulse'
                                            : hasSample
                                            ? 'bg-green-500/15 border-green-500/40 text-green-200'
                                            : 'bg-white/[0.02] border-white/10 text-white/60 hover:text-white'
                                    }`}
                                >
                                    <div className="flex items-center justify-between text-xs font-mono font-bold">
                                        <span>Muestra {idx + 1}/3</span>
                                        {hasSample ? <Check className="w-3.5 h-3.5 text-green-400" /> : <Mic className="w-3.5 h-3.5" />}
                                    </div>
                                    <p className="text-[10px] text-white/45 mt-1 truncate">
                                        {isRecThis ? 'Hablá ahora (3s)...' : hasSample ? 'Grabada (clic para regrabar)' : samplePrompts[idx]}
                                    </p>
                                </button>
                            );
                        })}
                    </div>

                    {recordedCount > 0 && !isEnrolling && (
                        <div className="flex items-center justify-between gap-2 bg-aegis-cyan/10 border border-aegis-cyan/30 rounded-xl px-3 py-2">
                            <span className="text-xs font-mono text-aegis-cyan">
                                {recordedCount}/3 muestras listas para &ldquo;{enrollLabel.trim() || 'Mi voz'}&rdquo;
                            </span>
                            <button
                                type="button"
                                onClick={handleSubmitRecordedSamples}
                                disabled={isSavingVoice || !enrollLabel.trim()}
                                className="px-3.5 py-1.5 rounded-lg bg-aegis-cyan text-black font-mono text-xs font-bold uppercase disabled:opacity-40"
                            >
                                {isSavingVoice ? 'Guardando...' : 'Guardar Voz Autorizada'}
                            </button>
                        </div>
                    )}

                    {(isEnrolling || isTestingSpeaker) && (
                        <div className="space-y-1.5">
                            <p className="text-[11px] font-mono text-amber-300">
                                {activeSampleIdx !== null
                                    ? `Muestra ${activeSampleIdx + 1}/3 — Decí: ${samplePrompts[activeSampleIdx]}`
                                    : 'Hablá naturalmente durante 3 segundos...'}
                            </p>
                            <div className="w-full h-1.5 bg-white/10 rounded-full overflow-hidden">
                                <div
                                    className="h-full bg-aegis-cyan transition-all duration-75"
                                    style={{ width: `${Math.round(enrollLevel * 100)}%` }}
                                />
                            </div>
                        </div>
                    )}

                    {biometricStatusMsg && (
                        <p className="text-xs font-mono text-white/85 bg-white/5 border border-white/10 rounded-lg px-3 py-2">
                            {biometricStatusMsg}
                        </p>
                    )}

                    {enrolledProfiles.length > 0 ? (
                        <div className="flex flex-wrap gap-2 pt-1">
                            {enrolledProfiles.map((p) => (
                                <div
                                    key={p.id}
                                    className="flex items-center gap-2 px-3 py-1.5 rounded-lg bg-white/5 border border-white/10 text-xs font-mono text-white/80"
                                >
                                    <span>{p.label}</span>
                                    <span className="text-[10px] text-white/40">({p.sample_count} muestras)</span>
                                    <button
                                        type="button"
                                        onClick={() => handleDeleteEnrolledVoice(p.id)}
                                        className="text-white/30 hover:text-red-400 transition-colors"
                                        title="Eliminar voz"
                                    >
                                        <Trash2 className="w-3.5 h-3.5" />
                                    </button>
                                </div>
                            ))}
                        </div>
                    ) : (
                        <p className="text-[11px] text-white/40">
                            Aún no cargaste muestras de tu voz. Grabá 3 muestras acá arriba para que solo responda a tu voz.
                        </p>
                    )}
                </div>
            </div>
        </>
    );
};

export default SirenActivationCard;
