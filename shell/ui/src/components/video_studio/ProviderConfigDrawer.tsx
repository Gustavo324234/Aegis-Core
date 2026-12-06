import React from 'react';
import { Cpu } from 'lucide-react';
import { VideoStudioStatus } from './types';

interface ProviderConfigDrawerProps {
    studioStatus: VideoStudioStatus | null;
    cfgPexelsKey: string;
    setCfgPexelsKey: (v: string) => void;
    cfgElevenKey: string;
    setCfgElevenKey: (v: string) => void;
    cfgLocalImageUrl: string;
    setCfgLocalImageUrl: (v: string) => void;
    cfgLocalImageMode: string;
    setCfgLocalImageMode: (v: string) => void;
    cfgLocalTtsUrl: string;
    setCfgLocalTtsUrl: (v: string) => void;
    cfgLocalVideoUrl: string;
    setCfgLocalVideoUrl: (v: string) => void;
    busyAction: string | null;
    onSaveConfig: () => Promise<void>;
    onClose: () => void;
}

export const ProviderConfigDrawer: React.FC<ProviderConfigDrawerProps> = ({
    studioStatus,
    cfgPexelsKey,
    setCfgPexelsKey,
    cfgElevenKey,
    setCfgElevenKey,
    cfgLocalImageUrl,
    setCfgLocalImageUrl,
    cfgLocalImageMode,
    setCfgLocalImageMode,
    cfgLocalTtsUrl,
    setCfgLocalTtsUrl,
    cfgLocalVideoUrl,
    setCfgLocalVideoUrl,
    busyAction,
    onSaveConfig,
    onClose,
}) => (
                <div className="p-5 rounded-2xl bg-[#0e131b] border border-aegis-cyan/30 space-y-4">
                    <div className="flex items-center justify-between">
                        <div>
                            <h4 className="text-sm font-bold text-white flex items-center gap-2">
                                <Cpu className="w-4 h-4 text-aegis-cyan" />
                                Motores Extra y Endpoints de IA Local (GPU / Offline)
                            </h4>
                            <p className="text-[11px] text-white/50 mt-0.5">
                                Gemini, OpenAI y Groq se toman automáticamente de Settings → Proveedores (y Pollinations Flux IA funciona gratis sin key). Acá podés sumar Pixabay (videos MP4 gratis en pixabay.com/api/docs), ElevenLabs o tus servidores locales (ComfyUI, Automatic1111, Piper/Kokoro).
                            </p>
                        </div>
                        <button
                            onClick={onClose}
                            className="text-xs font-mono text-white/50 hover:text-white"
                        >
                            Cerrar
                        </button>
                    </div>

                    <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
                        <div className="space-y-2 p-3.5 rounded-xl bg-black/40 border border-white/10">
                            <p className="text-xs font-mono uppercase text-purple-300 font-bold">
                                Claves Multimedia Opcionales
                            </p>
                            <div>
                                <label className="text-[11px] font-mono text-white/60 block mb-1">
                                    Pixabay / Pexels API Key (Stock Videos/Fotos HD Gratis) {studioStatus?.config.has_pexels_key ? '· ✓ Guardada' : ''}
                                </label>
                                <input
                                    type="password"
                                    value={cfgPexelsKey}
                                    onChange={(e) => setCfgPexelsKey(e.target.value)}
                                    placeholder={studioStatus?.config.has_pexels_key ? '•••••••• (dejar vacío para mantener)' : 'Pegar API key gratuita de pixabay.com/api/docs (ej: 12345678-abc...)'}
                                    className="w-full px-3 py-2 rounded-lg bg-black/60 border border-white/15 text-xs text-white outline-none"
                                />
                            </div>
                            <div>
                                <label className="text-[11px] font-mono text-white/60 block mb-1">
                                    ElevenLabs API Key (Voces Ultra Realistas) {studioStatus?.providers.has_elevenlabs_key ? '· ✓ Guardada' : ''}
                                </label>
                                <input
                                    type="password"
                                    value={cfgElevenKey}
                                    onChange={(e) => setCfgElevenKey(e.target.value)}
                                    placeholder={studioStatus?.providers.has_elevenlabs_key ? '•••••••• (guardada en clave cifrada)' : 'sk_...'}
                                    className="w-full px-3 py-2 rounded-lg bg-black/60 border border-white/15 text-xs text-white outline-none"
                                />
                            </div>
                        </div>

                        <div className="space-y-2 p-3.5 rounded-xl bg-black/40 border border-white/10">
                            <p className="text-xs font-mono uppercase text-aegis-cyan font-bold">
                                IA Local en PC Propia (ComfyUI / A1111 / Piper)
                            </p>
                            <div className="grid grid-cols-3 gap-2">
                                <input
                                    value={cfgLocalImageUrl}
                                    onChange={(e) => setCfgLocalImageUrl(e.target.value)}
                                    placeholder="URL Imagen/Video Local (ej: http://127.0.0.1:8188)"
                                    className="col-span-2 px-3 py-2 rounded-lg bg-black/60 border border-white/15 text-xs text-white outline-none"
                                />
                                <select
                                    value={cfgLocalImageMode}
                                    onChange={(e) => setCfgLocalImageMode(e.target.value)}
                                    className="px-2 py-2 rounded-lg bg-black/60 border border-white/15 text-xs text-white outline-none"
                                >
                                    <option value="auto">Auto (:8188/:7860)</option>
                                    <option value="comfyui">ComfyUI</option>
                                    <option value="a1111">Automatic1111</option>
                                    <option value="openai_image">OpenAI Compatible</option>
                                </select>
                            </div>
                            <input
                                value={cfgLocalTtsUrl}
                                onChange={(e) => setCfgLocalTtsUrl(e.target.value)}
                                placeholder="URL TTS Local (ej: http://127.0.0.1:8880 para Kokoro/Piper)"
                                className="w-full px-3 py-2 rounded-lg bg-black/60 border border-white/15 text-xs text-white outline-none"
                            />
                            <input
                                value={cfgLocalVideoUrl}
                                onChange={(e) => setCfgLocalVideoUrl(e.target.value)}
                                placeholder="URL Video Local opcional (ej: Wan/LTX ComfyUI)"
                                className="w-full px-3 py-2 rounded-lg bg-black/60 border border-white/15 text-xs text-white outline-none"
                            />
                        </div>
                    </div>

                    <div className="flex justify-end gap-2">
                        <button
                            disabled={busyAction === 'config'}
                            onClick={() => void onSaveConfig()}
                            className="px-4 py-2 rounded-xl bg-aegis-cyan text-black font-mono text-xs font-bold hover:opacity-90"
                        >
                            Guardar Configuración Segura
                        </button>
                    </div>
                </div>
);
