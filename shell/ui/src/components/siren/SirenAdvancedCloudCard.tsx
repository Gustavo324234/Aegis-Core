import React from 'react';
import {
    Eye,
    EyeOff,
    ChevronDown,
    ChevronUp,
    Sliders,
    RefreshCw,
    Save,
} from 'lucide-react';

interface SirenAdvancedCloudCardProps {
    showAdvancedCloud: boolean;
    setShowAdvancedCloud: (value: boolean) => void;
    sttProvider: string;
    setSttProvider: (value: string) => void;
    sttApiKey: string;
    setSttApiKey: (value: string) => void;
    showSttKey: boolean;
    setShowSttKey: (value: boolean) => void;
    provider: string;
    setProvider: (value: string) => void;
    apiKey: string;
    setApiKey: (value: string) => void;
    showKey: boolean;
    setShowKey: (value: boolean) => void;
    isSavingCloud: boolean;
    handleSaveCloudConfig: (e: React.FormEvent) => void;
}

const SirenAdvancedCloudCard: React.FC<SirenAdvancedCloudCardProps> = ({
    showAdvancedCloud,
    setShowAdvancedCloud,
    sttProvider,
    setSttProvider,
    sttApiKey,
    setSttApiKey,
    showSttKey,
    setShowSttKey,
    provider,
    setProvider,
    apiKey,
    setApiKey,
    showKey,
    setShowKey,
    isSavingCloud,
    handleSaveCloudConfig,
}) => {
    return (
        <>
            {/* Opciones Cloud Avanzadas (Opcional, plegado por defecto) */}
            <div className="glass rounded-2xl border border-white/10 overflow-hidden">
                <button
                    type="button"
                    onClick={() => setShowAdvancedCloud(!showAdvancedCloud)}
                    className="w-full p-5 flex items-center justify-between text-left hover:bg-white/[0.02] transition-colors"
                >
                    <div className="flex items-center gap-3">
                        <Sliders className="w-4 h-4 text-white/40" />
                        <div>
                            <span className="text-xs font-mono font-bold uppercase tracking-wider text-white/60">
                                Opciones Avanzadas Cloud (Opcional — ElevenLabs / Groq Whisper)
                            </span>
                            <p className="text-[11px] text-white/30">
                                Solo si querés usar APIs externas pagas en lugar de la voz integrada del navegador
                            </p>
                        </div>
                    </div>
                    {showAdvancedCloud ? (
                        <ChevronUp className="w-4 h-4 text-white/40" />
                    ) : (
                        <ChevronDown className="w-4 h-4 text-white/40" />
                    )}
                </button>

                {showAdvancedCloud && (
                    <form onSubmit={handleSaveCloudConfig} className="p-6 pt-2 border-t border-white/5 space-y-4">
                        <div className="grid grid-cols-1 sm:grid-cols-2 gap-4">
                            <div className="space-y-1.5">
                                <label className="text-[11px] font-mono text-white/50 uppercase">
                                    Proveedor de Transcripción (STT)
                                </label>
                                <select
                                    value={sttProvider}
                                    onChange={(e) => setSttProvider(e.target.value)}
                                    className="w-full bg-black/50 border border-white/15 rounded-xl py-2.5 px-3 text-xs font-mono text-white"
                                >
                                    <option value="browser">Navegador integrado (Recomendado — Gratis)</option>
                                    <option value="groq">Groq Whisper Cloud (Requiere API Key)</option>
                                </select>
                            </div>

                            {sttProvider === 'groq' && (
                                <div className="space-y-1.5">
                                    <label className="text-[11px] font-mono text-white/50 uppercase">
                                        Groq API Key
                                    </label>
                                    <div className="relative">
                                        <input
                                            type={showSttKey ? 'text' : 'password'}
                                            value={sttApiKey}
                                            onChange={(e) => setSttApiKey(e.target.value)}
                                            placeholder="gsk_..."
                                            className="w-full bg-black/50 border border-white/15 rounded-xl py-2.5 px-3 pr-9 text-xs font-mono text-white"
                                        />
                                        <button
                                            type="button"
                                            onClick={() => setShowSttKey(!showSttKey)}
                                            className="absolute right-2.5 top-1/2 -translate-y-1/2 text-white/30 hover:text-white"
                                        >
                                            {showSttKey ? <EyeOff className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
                                        </button>
                                    </div>
                                </div>
                            )}
                        </div>

                        <div className="grid grid-cols-1 sm:grid-cols-2 gap-4">
                            <div className="space-y-1.5">
                                <label className="text-[11px] font-mono text-white/50 uppercase">
                                    Proveedor TTS Externo
                                </label>
                                <select
                                    value={provider}
                                    onChange={(e) => setProvider(e.target.value)}
                                    className="w-full bg-black/50 border border-white/15 rounded-xl py-2.5 px-3 text-xs font-mono text-white"
                                >
                                    <option value="browser">Voz Natural del Navegador (Recomendado)</option>
                                    <option value="elevenlabs">ElevenLabs Cloud (Requiere API Key)</option>
                                </select>
                            </div>

                            {provider === 'elevenlabs' && (
                                <div className="space-y-1.5">
                                    <label className="text-[11px] font-mono text-white/50 uppercase">
                                        ElevenLabs API Key
                                    </label>
                                    <div className="relative">
                                        <input
                                            type={showKey ? 'text' : 'password'}
                                            value={apiKey}
                                            onChange={(e) => setApiKey(e.target.value)}
                                            placeholder="sk_..."
                                            className="w-full bg-black/50 border border-white/15 rounded-xl py-2.5 px-3 pr-9 text-xs font-mono text-white"
                                        />
                                        <button
                                            type="button"
                                            onClick={() => setShowKey(!showKey)}
                                            className="absolute right-2.5 top-1/2 -translate-y-1/2 text-white/30 hover:text-white"
                                        >
                                            {showKey ? <EyeOff className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
                                        </button>
                                    </div>
                                </div>
                            )}
                        </div>

                        <button
                            type="submit"
                            disabled={isSavingCloud}
                            className="px-5 py-2.5 rounded-xl bg-white/10 hover:bg-white/15 border border-white/15 text-xs font-mono uppercase tracking-wider text-white flex items-center gap-2"
                        >
                            {isSavingCloud ? <RefreshCw className="w-3.5 h-3.5 animate-spin" /> : <Save className="w-3.5 h-3.5" />}
                            Guardar Opciones Cloud
                        </button>
                    </form>
                )}
            </div>
        </>
    );
};

export default SirenAdvancedCloudCard;
