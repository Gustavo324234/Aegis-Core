import React from 'react';
import { Mic, Image as ImageIcon, Video, Subtitles } from 'lucide-react';
import {
    ProviderReadiness,
    RuntimeStatus,
    VideoProject,
    VoiceOption,
} from './types';

function getEngineBadge(
    kind: string,
    readiness?: ProviderReadiness,
    runtime?: RuntimeStatus,
): { ok: boolean; hint: string } {
    if (!readiness) return { ok: true, hint: '' };
    switch (kind) {
        case 'edge_tts':
            return { ok: Boolean(runtime?.edge_tts_ready), hint: runtime?.edge_tts_ready ? 'Listo (Gratis)' : 'Se auto-instala' };
        case 'kinetic_card':
            return { ok: Boolean(runtime?.pillow_ready), hint: runtime?.pillow_ready ? 'Listo (Gratis)' : 'Se auto-instala' };
        case 'pollinations_ai':
            return { ok: true, hint: 'Listo (IA Gratis sin Key)' };
        case 'scene_auto':
        case 'disabled':
        case 'none':
        case 'inherit':
            return { ok: true, hint: 'Listo' };
        case 'openai_tts':
        case 'openai_image':
        case 'openai_whisper':
            return { ok: readiness.has_openai_key, hint: readiness.has_openai_key ? 'Key OK' : 'Falta key OpenAI' };
        case 'gemini_tts':
        case 'gemini_imagen':
        case 'google_veo':
            return { ok: readiness.has_gemini_key, hint: readiness.has_gemini_key ? 'Key Gemini OK' : 'Falta key Gemini' };
        case 'elevenlabs':
            return { ok: readiness.has_elevenlabs_key, hint: readiness.has_elevenlabs_key ? 'Key OK' : 'Falta key ElevenLabs' };
        case 'pexels_stock':
        case 'pixabay_stock':
            return { ok: readiness.has_pexels_key, hint: readiness.has_pexels_key ? 'Key Pixabay/Pexels OK' : 'Poner key Pixabay gratis en Claves' };
        case 'groq_whisper':
            return { ok: readiness.has_groq_key, hint: readiness.has_groq_key ? 'Key Groq OK' : 'Falta key Groq (usa Auto)' };
        case 'local_tts':
            return { ok: readiness.has_local_tts_url, hint: readiness.has_local_tts_url ? 'URL Local OK' : 'Configurar URL local' };
        case 'local_ai':
            return {
                ok: readiness.has_local_image_url || readiness.has_local_video_url,
                hint: readiness.has_local_image_url ? 'URL Local OK' : 'Configurar ComfyUI/A1111',
            };
        case 'whisper_local':
            return { ok: readiness.has_local_whisper, hint: readiness.has_local_whisper ? 'Modelo local OK' : 'Sin modelo .bin (usa Auto)' };
        default:
            return { ok: true, hint: '' };
    }
}

interface EngineSelectorGridProps {
    selectedProject: VideoProject;
    showProjectAdvanced: boolean;
    filteredVoices: VoiceOption[];
    readiness?: ProviderReadiness;
    runtime?: RuntimeStatus;
    onUpdateProjectEngines: (patch: Record<string, string>) => Promise<void>;
}

export const EngineSelectorGrid: React.FC<EngineSelectorGridProps> = ({
    selectedProject,
    showProjectAdvanced,
    filteredVoices,
    readiness,
    runtime,
    onUpdateProjectEngines,
}) => (
    <>
                                {/* Universal Engine Selector Grid — colapsable */}
                                {showProjectAdvanced && (
                                <div className="space-y-3 pt-2 border-t border-white/10">
                                <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-5 gap-3">
                                    <div>
                                        <label className="text-[10px] font-mono text-white/50 flex items-center gap-1 mb-1">
                                            <Mic className="w-3 h-3 text-aegis-cyan" /> Motor de Voz ({getEngineBadge(selectedProject.voice_engine, readiness, runtime).hint})
                                        </label>
                                        <select
                                            value={selectedProject.voice_engine}
                                            onChange={(e) =>
                                                void onUpdateProjectEngines({
                                                    preset: 'custom',
                                                    voice_engine: e.target.value,
                                                })
                                            }
                                            className="w-full px-2.5 py-1.5 rounded-lg bg-black/60 border border-white/15 text-xs text-white outline-none"
                                        >
                                            <option value="edge_tts">Edge TTS HD (Gratis · Masterizado)</option>
                                            <option value="gemini_tts">Gemini IA Studio (WAV HD · API)</option>
                                            <option value="openai_tts">OpenAI TTS HD (API)</option>
                                            <option value="elevenlabs">ElevenLabs (API)</option>
                                            <option value="local_tts">TTS Local (Piper/Kokoro)</option>
                                            <option value="none">Sin voz</option>
                                        </select>
                                    </div>

                                    <div>
                                        <label className="text-[10px] font-mono text-white/50 flex items-center gap-1 mb-1">
                                            <Mic className="w-3 h-3 text-purple-300" /> Locutor / Voz
                                        </label>
                                        <select
                                            value={selectedProject.voice_id}
                                            onChange={(e) =>
                                                void onUpdateProjectEngines({ voice_id: e.target.value })
                                            }
                                            className="w-full px-2.5 py-1.5 rounded-lg bg-black/60 border border-white/15 text-xs text-white outline-none"
                                        >
                                            {filteredVoices.map((v) => (
                                                <option key={v.id} value={v.id}>
                                                    {v.label}
                                                </option>
                                            ))}
                                        </select>
                                    </div>

                                    <div>
                                        <label className="text-[10px] font-mono text-white/50 flex items-center gap-1 mb-1">
                                            <ImageIcon className="w-3 h-3 text-pink-300" /> Visuales ({getEngineBadge(selectedProject.visual_engine).hint})
                                        </label>
                                        <select
                                            value={selectedProject.visual_engine}
                                            onChange={(e) =>
                                                void onUpdateProjectEngines({
                                                    preset: 'custom',
                                                    visual_engine: e.target.value,
                                                })
                                            }
                                            className="w-full px-2.5 py-1.5 rounded-lg bg-black/60 border border-white/15 text-xs text-white outline-none"
                                        >
                                            <option value="pollinations_ai">Pollinations Flux IA (Gratis sin Key ★)</option>
                                            <option value="kinetic_card">Placas Animadas (Gratis)</option>
                                            <option value="pexels_stock">Pixabay / Pexels Stock HD (Videos Gratis con Key)</option>
                                            <option value="gemini_imagen">Gemini Imagen (API)</option>
                                            <option value="openai_image">OpenAI Images (API)</option>
                                            <option value="google_veo">Google Veo Video IA (API)</option>
                                            <option value="local_ai">IA Local (ComfyUI / A1111)</option>
                                        </select>
                                    </div>

                                    <div>
                                        <label className="text-[10px] font-mono text-white/50 flex items-center gap-1 mb-1">
                                            <Video className="w-3 h-3 text-amber-300" /> Hook Escena 1
                                        </label>
                                        <select
                                            value={selectedProject.hook_video_engine}
                                            onChange={(e) =>
                                                void onUpdateProjectEngines({
                                                    preset: 'custom',
                                                    hook_video_engine: e.target.value,
                                                })
                                            }
                                            className="w-full px-2.5 py-1.5 rounded-lg bg-black/60 border border-white/15 text-xs text-white outline-none"
                                        >
                                            <option value="inherit">Igual al resto</option>
                                            <option value="pollinations_ai">Pollinations Flux IA (Gratis sin Key)</option>
                                            <option value="google_veo">Google Veo Video IA (Hook)</option>
                                            <option value="pexels_stock">Pixabay / Pexels Stock Video</option>
                                            <option value="gemini_imagen">Gemini Imagen</option>
                                            <option value="openai_image">OpenAI Images</option>
                                            <option value="local_ai">IA Local (GPU)</option>
                                            <option value="kinetic_card">Placa Animada</option>
                                        </select>
                                    </div>

                                    <div>
                                        <label className="text-[10px] font-mono text-white/50 flex items-center gap-1 mb-1">
                                            <Subtitles className="w-3 h-3 text-emerald-300" /> Subtítulos ({getEngineBadge(selectedProject.subtitle_engine).hint})
                                        </label>
                                        <select
                                            value={selectedProject.subtitle_engine}
                                            onChange={(e) =>
                                                void onUpdateProjectEngines({
                                                    preset: 'custom',
                                                    subtitle_engine: e.target.value,
                                                })
                                            }
                                            className="w-full px-2.5 py-1.5 rounded-lg bg-black/60 border border-white/15 text-xs text-white outline-none"
                                        >
                                            <option value="scene_auto">Sync Auto (Gratis)</option>
                                            <option value="groq_whisper">Groq Whisper (Palabra)</option>
                                            <option value="openai_whisper">OpenAI Whisper</option>
                                            <option value="whisper_local">Whisper.cpp Local</option>
                                            <option value="disabled">Sin subtítulos</option>
                                        </select>
                                    </div>
                                </div>
                                </div>
                                )}

                                <div className="flex flex-wrap items-center gap-3 text-[11px] font-mono text-white/55">
                                    <span>Subtítulos:</span>
                                    {[
                                        { id: 'tiktok_bold', label: 'TikTok Karaoke' },
                                        { id: 'amber_highlight', label: 'Amarillo Viral' },
                                        { id: 'clean_bottom', label: 'Minimal' },
                                    ].map((st) => (
                                        <button
                                            key={st.id}
                                            onClick={() => void onUpdateProjectEngines({ subtitle_style: st.id })}
                                            className={`px-2 py-0.5 rounded border ${
                                                selectedProject.subtitle_style === st.id
                                                    ? 'bg-emerald-500/20 border-emerald-400/40 text-emerald-200'
                                                    : 'bg-black/40 border-white/10 text-white/50 hover:text-white'
                                            }`}
                                        >
                                            {st.label}
                                        </button>
                                    ))}
                                    <span className="ml-2">Música:</span>
                                    {[
                                        { id: 'ambient_pulse', label: 'Pulso Tech' },
                                        { id: 'cinematic_pad', label: 'Pad Suave' },
                                        { id: 'none', label: 'Sin Música' },
                                    ].map((bg) => (
                                        <button
                                            key={bg.id}
                                            onClick={() => void onUpdateProjectEngines({ bgm_style: bg.id })}
                                            className={`px-2 py-0.5 rounded border ${
                                                (selectedProject.bgm_style || 'ambient_pulse') === bg.id
                                                    ? 'bg-purple-500/25 border-purple-400/45 text-purple-200'
                                                    : 'bg-black/40 border-white/10 text-white/50 hover:text-white'
                                            }`}
                                        >
                                            {bg.label}
                                        </button>
                                    ))}
                                    <span className="ml-auto flex items-center gap-1.5">
                                        Formato:
                                        {(['9:16', '16:9', '1:1'] as const).map((ar) => (
                                            <button
                                                key={ar}
                                                onClick={() => void onUpdateProjectEngines({ aspect_ratio: ar })}
                                                className={`px-2 py-0.5 rounded border ${
                                                    selectedProject.aspect_ratio === ar
                                                        ? 'bg-aegis-cyan/20 border-aegis-cyan/40 text-aegis-cyan'
                                                        : 'bg-black/40 border-white/10 text-white/50'
                                                }`}
                                            >
                                                {ar}
                                            </button>
                                        ))}
                                    </span>
                                </div>
    </>
);
