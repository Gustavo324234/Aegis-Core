import React, { useRef, useState } from 'react';
import { Trash2, Upload, RefreshCw, ChevronUp, ChevronDown, FileText } from 'lucide-react';
import { VideoProject } from './types';
import { SceneVisualPreview } from './MediaPreviews';

interface SceneListEditorProps {
    selectedProject: VideoProject;
    tenantId: string | null;
    sessionKey: string | null;
    busyAction: string | null;
    onGenerateAssets: (sceneId?: string) => Promise<void>;
    onManageScene: (payload: Record<string, unknown>) => Promise<void>;
    onUploadSceneMedia: (sceneId: string, file: File) => Promise<void>;
}

export const SceneListEditor: React.FC<SceneListEditorProps> = ({
    selectedProject,
    tenantId,
    sessionKey,
    busyAction,
    onGenerateAssets,
    onManageScene,
    onUploadSceneMedia,
}) => {
    const [addSceneTitle, setAddSceneTitle] = useState('');
    const [addSceneNarration, setAddSceneNarration] = useState('');
    const [addSceneVisualPrompt, setAddSceneVisualPrompt] = useState('');
    const fileInputRefs = useRef<Record<string, HTMLInputElement | null>>({});

    return (
                            <div className="space-y-3">
                                <h4 className="text-xs font-mono uppercase tracking-wider text-white/55 font-bold">
                                    Storyboard Editable ({selectedProject.scenes.length} escenas)
                                </h4>

                                {selectedProject.scenes.map((sc, idx) => (
                                    <div
                                        key={sc.id}
                                        className="p-4 rounded-2xl bg-white/[0.03] border border-white/10 grid grid-cols-1 md:grid-cols-12 gap-4"
                                    >
                                        <div className="md:col-span-8 space-y-2.5">
                                            <div className="flex flex-wrap items-center justify-between gap-2">
                                                <div className="flex items-center gap-2">
                                                    <span className="px-2 py-0.5 rounded-full text-[10px] font-mono font-bold bg-purple-500/20 text-purple-200 border border-purple-400/30">
                                                        #{idx + 1}
                                                    </span>
                                                    <input
                                                        defaultValue={sc.title}
                                                        onBlur={(e) => {
                                                            if (e.target.value.trim() !== sc.title) {
                                                                void onManageScene({
                                                                    action: 'update',
                                                                    scene_id: sc.id,
                                                                    title: e.target.value,
                                                                });
                                                            }
                                                        }}
                                                        className="bg-transparent border-b border-transparent hover:border-white/20 focus:border-aegis-cyan text-sm font-bold text-white outline-none"
                                                    />
                                                </div>

                                                <div className="flex items-center gap-1">
                                                    {idx > 0 && (
                                                        <button
                                                            onClick={() =>
                                                                void onManageScene({
                                                                    action: 'move',
                                                                    scene_id: sc.id,
                                                                    new_index: idx - 1,
                                                                })
                                                            }
                                                            className="p-1 text-white/40 hover:text-white"
                                                            title="Subir escena"
                                                        >
                                                            <ChevronUp className="w-3.5 h-3.5" />
                                                        </button>
                                                    )}
                                                    {idx < selectedProject.scenes.length - 1 && (
                                                        <button
                                                            onClick={() =>
                                                                void onManageScene({
                                                                    action: 'move',
                                                                    scene_id: sc.id,
                                                                    new_index: idx + 1,
                                                                })
                                                            }
                                                            className="p-1 text-white/40 hover:text-white"
                                                            title="Bajar escena"
                                                        >
                                                            <ChevronDown className="w-3.5 h-3.5" />
                                                        </button>
                                                    )}
                                                    <button
                                                        disabled={Boolean(busyAction)}
                                                        onClick={() => void onGenerateAssets(sc.id)}
                                                        className="px-2.5 py-1 rounded-lg bg-white/10 hover:bg-purple-500/30 text-[11px] font-mono text-white flex items-center gap-1"
                                                    >
                                                        <RefreshCw className="w-3 h-3" />
                                                        Regenerar
                                                    </button>
                                                    <button
                                                        onClick={() =>
                                                            void onManageScene({
                                                                action: 'delete',
                                                                scene_id: sc.id,
                                                            })
                                                        }
                                                        className="p-1.5 text-white/35 hover:text-red-400"
                                                        title="Eliminar escena"
                                                    >
                                                        <Trash2 className="w-3.5 h-3.5" />
                                                    </button>
                                                </div>
                                            </div>

                                            <div className="space-y-2">
                                                <div>
                                                    <label className="text-[10px] font-mono text-white/40 block">
                                                        Texto Locutado (Voz IA + Subtítulos)
                                                    </label>
                                                    <textarea
                                                        defaultValue={sc.narration_text}
                                                        rows={2}
                                                        onBlur={(e) => {
                                                            if (e.target.value.trim() !== sc.narration_text) {
                                                                void onManageScene({
                                                                    action: 'update',
                                                                    scene_id: sc.id,
                                                                    narration_text: e.target.value,
                                                                });
                                                            }
                                                        }}
                                                        className="w-full px-2.5 py-1.5 rounded-lg bg-black/50 border border-white/10 text-xs text-white outline-none focus:border-aegis-cyan"
                                                    />
                                                </div>
                                                <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                                                    <div>
                                                        <label className="text-[10px] font-mono text-white/40 block">
                                                            Texto en Pantalla / Placa
                                                        </label>
                                                        <input
                                                            defaultValue={sc.on_screen_text}
                                                            onBlur={(e) => {
                                                                if (e.target.value.trim() !== sc.on_screen_text) {
                                                                    void onManageScene({
                                                                        action: 'update',
                                                                        scene_id: sc.id,
                                                                        on_screen_text: e.target.value,
                                                                    });
                                                                }
                                                            }}
                                                            className="w-full px-2.5 py-1.5 rounded-lg bg-black/50 border border-white/10 text-xs text-white outline-none"
                                                        />
                                                    </div>
                                                    <div>
                                                        <label className="text-[10px] font-mono text-white/40 block">
                                                            Prompt Visual / Stock Keywords
                                                        </label>
                                                        <input
                                                            defaultValue={sc.visual_prompt}
                                                            onBlur={(e) => {
                                                                if (e.target.value.trim() !== sc.visual_prompt) {
                                                                    void onManageScene({
                                                                        action: 'update',
                                                                        scene_id: sc.id,
                                                                        visual_prompt: e.target.value,
                                                                    });
                                                                }
                                                            }}
                                                            className="w-full px-2.5 py-1.5 rounded-lg bg-black/50 border border-white/10 text-xs text-white outline-none"
                                                        />
                                                    </div>
                                                </div>

                                                <div className="flex flex-wrap items-center gap-2 pt-1">
                                                    <select
                                                        value={sc.visual_override || 'inherit'}
                                                        onChange={(e) =>
                                                            void onManageScene({
                                                                action: 'update',
                                                                scene_id: sc.id,
                                                                visual_override: e.target.value,
                                                            })
                                                        }
                                                        className="px-2 py-1 rounded bg-black/60 border border-white/15 text-[11px] font-mono text-white/80 outline-none"
                                                    >
                                                        <option value="inherit">Visual: Heredado del proyecto</option>
                                                        <option value="pollinations_ai">Esta escena: Pollinations Flux IA (Gratis)</option>
                                                        <option value="kinetic_card">Esta escena: Placa Animada (Gratis)</option>
                                                        <option value="pexels_stock">Esta escena: Pixabay / Pexels Stock HD</option>
                                                        <option value="gemini_imagen">Esta escena: Gemini Imagen</option>
                                                        <option value="openai_image">Esta escena: OpenAI Images</option>
                                                        <option value="google_veo">Esta escena: Google Veo Video IA</option>
                                                        <option value="local_ai">Esta escena: IA Local (GPU)</option>
                                                    </select>

                                                    <select
                                                        value={sc.motion_effect}
                                                        onChange={(e) =>
                                                            void onManageScene({
                                                                action: 'update',
                                                                scene_id: sc.id,
                                                                motion_effect: e.target.value,
                                                            })
                                                        }
                                                        className="px-2 py-1 rounded bg-black/60 border border-white/15 text-[11px] font-mono text-white/80 outline-none"
                                                    >
                                                        <option value="zoom_in">Movimiento: Zoom In</option>
                                                        <option value="zoom_out">Movimiento: Zoom Out</option>
                                                        <option value="pan_left">Movimiento: Paneo</option>
                                                        <option value="static">Estático</option>
                                                    </select>

                                                    <input
                                                        ref={(el) => {
                                                            fileInputRefs.current[sc.id] = el;
                                                        }}
                                                        type="file"
                                                        accept="image/*,video/*,audio/*"
                                                        className="hidden"
                                                        onChange={(e) => {
                                                            const f = e.target.files?.[0];
                                                            if (f) void onUploadSceneMedia(sc.id, f);
                                                            e.target.value = '';
                                                        }}
                                                    />
                                                    <button
                                                        onClick={() => fileInputRefs.current[sc.id]?.click()}
                                                        className="px-2.5 py-1 rounded bg-white/5 hover:bg-white/15 border border-white/15 text-[11px] font-mono text-aegis-cyan flex items-center gap-1"
                                                        title="Subir tu propia imagen, video o audio para esta escena"
                                                    >
                                                        <Upload className="w-3 h-3" />
                                                        Subir Foto/Clip/Audio
                                                    </button>
                                                </div>

                                                {sc.error && (
                                                    <p className="text-[11px] font-mono text-red-300 bg-red-500/10 border border-red-400/25 px-2.5 py-1.5 rounded-lg">
                                                        ⚠ {sc.error}
                                                    </p>
                                                )}
                                            </div>
                                        </div>

                                        <div className="md:col-span-4 flex flex-col justify-between">
                                            <SceneVisualPreview
                                                projectId={selectedProject.id}
                                                scene={sc}
                                                tenantId={tenantId}
                                                sessionKey={sessionKey}
                                                updatedAt={selectedProject.updated_at}
                                            />
                                        </div>
                                    </div>
                                ))}

                                {/* Add Scene Form */}
                                <div className="p-4 rounded-2xl bg-white/[0.02] border border-dashed border-white/15 space-y-2.5">
                                    <p className="text-xs font-mono text-white/60 font-bold flex items-center gap-1.5">
                                        <FileText className="w-3.5 h-3.5 text-aegis-cyan" />
                                        + Agregar escena al final
                                    </p>
                                    <div className="grid grid-cols-1 sm:grid-cols-3 gap-2">
                                        <input
                                            value={addSceneTitle}
                                            onChange={(e) => setAddSceneTitle(e.target.value)}
                                            placeholder="Título escena..."
                                            className="px-2.5 py-2 rounded-lg bg-black/50 border border-white/15 text-xs text-white outline-none"
                                        />
                                        <input
                                            value={addSceneNarration}
                                            onChange={(e) => setAddSceneNarration(e.target.value)}
                                            placeholder="Texto hablado..."
                                            className="px-2.5 py-2 rounded-lg bg-black/50 border border-white/15 text-xs text-white outline-none"
                                        />
                                        <div className="flex gap-2">
                                            <input
                                                value={addSceneVisualPrompt}
                                                onChange={(e) => setAddSceneVisualPrompt(e.target.value)}
                                                placeholder="Prompt visual..."
                                                className="flex-1 px-2.5 py-2 rounded-lg bg-black/50 border border-white/15 text-xs text-white outline-none"
                                            />
                                            <button
                                                disabled={!addSceneTitle.trim() && !addSceneNarration.trim()}
                                                onClick={async () => {
                                                    await onManageScene({
                                                        action: 'add',
                                                        title: addSceneTitle.trim() || 'Escena extra',
                                                        narration_text: addSceneNarration.trim(),
                                                        on_screen_text: addSceneTitle.trim(),
                                                        visual_prompt: addSceneVisualPrompt.trim() || addSceneNarration.trim(),
                                                    });
                                                    setAddSceneTitle('');
                                                    setAddSceneNarration('');
                                                    setAddSceneVisualPrompt('');
                                                }}
                                                className="px-3 py-2 rounded-lg bg-aegis-cyan text-black font-mono text-xs font-bold disabled:opacity-40"
                                            >
                                                Agregar
                                            </button>
                                        </div>
                                    </div>
                                </div>
                            </div>
    );
};
