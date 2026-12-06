import React from 'react';
import { Play, Settings2, Wand2, Loader2, ChevronUp, ChevronDown, FileText } from 'lucide-react';
import { PRESET_OPTIONS, VideoStudioStatus } from './types';

interface CreateProjectDrawerProps {
    studioStatus: VideoStudioStatus | null;
    newScriptId: string;
    setNewScriptId: (v: string) => void;
    newTitle: string;
    setNewTitle: (v: string) => void;
    newPrompt: string;
    setNewPrompt: (v: string) => void;
    newAspect: string;
    setNewAspect: (v: string) => void;
    newPreset: string;
    setNewPreset: (v: string) => void;
    useAiStoryboard: boolean;
    setUseAiStoryboard: (v: boolean) => void;
    showCreateAdvanced: boolean;
    setShowCreateAdvanced: React.Dispatch<React.SetStateAction<boolean>>;
    busyAction: string | null;
    onCreateProject: (autoRender?: boolean) => Promise<void>;
    onClose: () => void;
}

export const CreateProjectDrawer: React.FC<CreateProjectDrawerProps> = ({
    studioStatus,
    newScriptId,
    setNewScriptId,
    newTitle,
    setNewTitle,
    newPrompt,
    setNewPrompt,
    newAspect,
    setNewAspect,
    newPreset,
    setNewPreset,
    useAiStoryboard,
    setUseAiStoryboard,
    showCreateAdvanced,
    setShowCreateAdvanced,
    busyAction,
    onCreateProject,
    onClose,
}) => (
                <div className="p-5 rounded-2xl bg-[#0e131b] border border-purple-400/35 space-y-4">
                    <div className="flex items-center justify-between">
                        <div>
                            <h4 className="text-sm font-bold text-white flex items-center gap-2">
                                <Wand2 className="w-4 h-4 text-purple-300" />
                                Crear Video con IA (Modo Automático)
                            </h4>
                            <p className="text-[11px] text-white/50 mt-0.5">
                                Solo escribí la idea o pegá un guion y elegí el formato: Aegis elige el mejor motor y exporta el MP4 sin configuración manual.
                            </p>
                        </div>
                        <button
                            onClick={onClose}
                            className="text-xs font-mono text-white/50 hover:text-white"
                        >
                            Cancelar
                        </button>
                    </div>

                    <div className="space-y-3">
                        <div className="grid grid-cols-1 lg:grid-cols-12 gap-3">
                            {(studioStatus?.creator_scripts?.length ?? 0) > 0 && (
                                <div className="lg:col-span-5">
                                    <label className="text-[11px] font-mono text-white/60 block mb-1">
                                        Importar Guion de Creator Studio (opcional)
                                    </label>
                                    <select
                                        value={newScriptId}
                                        onChange={(e) => {
                                            const sid = e.target.value;
                                            setNewScriptId(sid);
                                            const found = studioStatus?.creator_scripts.find((s) => s.id === sid);
                                            if (found) {
                                                setNewTitle(found.title);
                                                setNewAspect(found.platform === 'youtube' ? '16:9' : '9:16');
                                            }
                                        }}
                                        className="w-full px-3 py-2 rounded-lg bg-black/60 border border-white/15 text-xs text-white outline-none"
                                    >
                                        <option value="">-- Escribir tema/guion libre abajo --</option>
                                        {(studioStatus?.creator_scripts || []).map((scr) => (
                                            <option key={scr.id} value={scr.id}>
                                                [{scr.platform}] {scr.title}
                                            </option>
                                        ))}
                                    </select>
                                </div>
                            )}
                            <div className={(studioStatus?.creator_scripts?.length ?? 0) > 0 ? 'lg:col-span-7' : 'lg:col-span-12'}>
                                <label className="text-[11px] font-mono text-white/60 block mb-1">
                                    Título (opcional)
                                </label>
                                <input
                                    value={newTitle}
                                    onChange={(e) => setNewTitle(e.target.value)}
                                    placeholder="Ej: 3 ventajas de tener tu IA privada con Aegis OS"
                                    className="w-full px-3 py-2 rounded-lg bg-black/60 border border-white/15 text-xs text-white outline-none focus:border-purple-400"
                                />
                            </div>
                        </div>

                        <textarea
                            value={newPrompt}
                            onChange={(e) => setNewPrompt(e.target.value)}
                            rows={3}
                            placeholder={
                                newScriptId
                                    ? 'Usará el guion seleccionado de Creator Studio (podés dejarlo vacío o agregar indicaciones)...'
                                    : 'Escribí el tema, guion o las escenas que querés que Aegis locute y edite en MP4...'
                            }
                            className="w-full px-3 py-2 rounded-lg bg-black/60 border border-white/15 text-xs text-white outline-none focus:border-purple-400"
                        />

                        <div>
                            <label className="text-[11px] font-mono text-white/60 block mb-1">
                                Formato de Pantalla
                            </label>
                            <div className="grid grid-cols-3 gap-2">
                                {[
                                    { id: '9:16', label: '9:16 Vertical (Reels/TikTok)' },
                                    { id: '16:9', label: '16:9 Horizontal (YouTube)' },
                                    { id: '1:1', label: '1:1 Cuadrado' },
                                ].map((fmt) => (
                                    <button
                                        key={fmt.id}
                                        onClick={() => setNewAspect(fmt.id)}
                                        className={`px-2.5 py-2 rounded-lg text-[11px] font-mono border text-center ${
                                            newAspect === fmt.id
                                                ? 'bg-purple-500/25 border-purple-400 text-purple-100 font-bold'
                                                : 'bg-black/40 border-white/10 text-white/60 hover:text-white'
                                        }`}
                                    >
                                        {fmt.label}
                                    </button>
                                ))}
                            </div>
                        </div>

                        <div className="pt-1 border-t border-white/10">
                            <button
                                type="button"
                                onClick={() => setShowCreateAdvanced((v) => !v)}
                                className="text-[11px] font-mono text-white/60 hover:text-aegis-cyan flex items-center gap-1.5"
                            >
                                <Settings2 className="w-3.5 h-3.5" />
                                {showCreateAdvanced ? 'Ocultar configuración avanzada' : 'Configuración avanzada de motores (opcional)'}
                                {showCreateAdvanced ? <ChevronUp className="w-3 h-3" /> : <ChevronDown className="w-3 h-3" />}
                            </button>

                            {showCreateAdvanced && (
                                <div className="mt-3 space-y-3 p-3 rounded-xl bg-black/35 border border-white/10">
                                    {!newScriptId && (
                                        <label className="flex items-center gap-2 text-xs text-white/75 cursor-pointer">
                                            <input
                                                type="checkbox"
                                                checked={useAiStoryboard}
                                                onChange={(e) => setUseAiStoryboard(e.target.checked)}
                                            />
                                            Usar LLM para desglosar automáticamente el Storyboard por escenas (Hook + Desarrollo + CTA)
                                        </label>
                                    )}
                                    <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2">
                                        {PRESET_OPTIONS.map((p) => (
                                            <button
                                                key={p.id}
                                                onClick={() => setNewPreset(p.id)}
                                                className={`p-2.5 rounded-xl border text-left transition-all ${
                                                    newPreset === p.id
                                                        ? 'bg-aegis-cyan/15 border-aegis-cyan/50 text-white'
                                                        : 'bg-black/40 border-white/10 text-white/65 hover:border-white/25'
                                                }`}
                                            >
                                                <p className="text-xs font-mono font-bold text-aegis-cyan">
                                                    {p.label}
                                                </p>
                                                <p className="text-[10px] text-white/55 mt-0.5">{p.desc}</p>
                                            </button>
                                        ))}
                                    </div>
                                </div>
                            )}
                        </div>
                    </div>

                    <div className="flex flex-wrap justify-end gap-2">
                        <button
                            disabled={busyAction === 'create' || (!newTitle.trim() && !newPrompt.trim() && !newScriptId)}
                            onClick={() => void onCreateProject(false)}
                            className="px-4 py-2.5 rounded-xl bg-white/5 hover:bg-white/10 border border-white/15 text-white/80 font-mono text-xs disabled:opacity-40 flex items-center gap-2"
                        >
                            <FileText className="w-3.5 h-3.5" />
                            Solo crear borrador / editar escenas
                        </button>
                        <button
                            disabled={busyAction === 'create' || (!newTitle.trim() && !newPrompt.trim() && !newScriptId)}
                            onClick={() => void onCreateProject(true)}
                            className="px-5 py-2.5 rounded-xl bg-gradient-to-r from-purple-500 to-aegis-cyan text-black font-mono text-xs font-bold disabled:opacity-40 flex items-center gap-2"
                        >
                            {busyAction === 'create' ? (
                                <Loader2 className="w-3.5 h-3.5 animate-spin" />
                            ) : (
                                <Play className="w-3.5 h-3.5" />
                            )}
                            Crear y Renderizar Video (Automático)
                        </button>
                    </div>
                </div>
);
