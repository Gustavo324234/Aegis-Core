import React from 'react';
import { Play, Wand2, Sparkles, Calendar, Settings2, ChevronUp, ChevronDown } from 'lucide-react';
import { ProviderReadiness, RuntimeStatus, VideoProject, VoiceOption } from './types';
import { FallbacksAppliedBanner } from './MediaPreviews';
import { EngineSelectorGrid } from './EngineSelectorGrid';

interface ProjectHeaderCardProps {
    selectedProject: VideoProject;
    busyAction: string | null;
    showProjectAdvanced: boolean;
    setShowProjectAdvanced: React.Dispatch<React.SetStateAction<boolean>>;
    filteredVoices: VoiceOption[];
    readiness?: ProviderReadiness;
    runtime?: RuntimeStatus;
    onRenderMp4: () => Promise<void>;
    onGenerateAssets: (sceneId?: string) => Promise<void>;
    onRebuildStoryboard: () => Promise<void>;
    onUpdateProjectEngines: (patch: Record<string, string>) => Promise<void>;
    onScheduleResult?: (projectTitle: string, platform: string) => void;
}

export const ProjectHeaderCard: React.FC<ProjectHeaderCardProps> = ({
    selectedProject,
    busyAction,
    showProjectAdvanced,
    setShowProjectAdvanced,
    filteredVoices,
    readiness,
    runtime,
    onRenderMp4,
    onGenerateAssets,
    onRebuildStoryboard,
    onUpdateProjectEngines,
    onScheduleResult,
}) => (
    <div className="p-4 rounded-2xl bg-white/[0.03] border border-white/10 space-y-4">
        <div className="flex flex-wrap items-start justify-between gap-3">
            <div>
                <div className="flex items-center gap-2 flex-wrap">
                    <h3 className="text-base font-bold text-white">{selectedProject.title}</h3>
                    <span className="text-[10px] font-mono px-2 py-0.5 rounded bg-white/10 text-aegis-cyan">
                        {selectedProject.aspect_ratio}
                    </span>
                    <span className="text-[10px] font-mono px-2 py-0.5 rounded bg-black/50 text-white/55 border border-white/10">
                        Voz: {selectedProject.voice_id} · Visual: {selectedProject.visual_engine}
                    </span>
                </div>
                {selectedProject.last_error && (
                    <p className="text-xs text-red-300 font-mono mt-1">
                        ⚠ {selectedProject.last_error}
                    </p>
                )}
            </div>

            <div className="flex flex-wrap items-center gap-2">
                <button
                    disabled={Boolean(busyAction)}
                    onClick={() => void onRenderMp4()}
                    className="px-4 py-2 rounded-xl bg-gradient-to-r from-purple-500 to-aegis-cyan hover:opacity-90 text-black font-mono text-xs font-bold flex items-center gap-1.5"
                >
                    <Play className="w-3.5 h-3.5" />
                    Producir MP4 Completo
                </button>

                <button
                    disabled={Boolean(busyAction)}
                    onClick={() => void onGenerateAssets()}
                    className="px-3 py-2 rounded-xl bg-white/5 hover:bg-white/10 border border-white/15 text-white/80 font-mono text-xs flex items-center gap-1.5"
                >
                    <Wand2 className="w-3.5 h-3.5 text-purple-300" />
                    Regenerar Recursos
                </button>

                <button
                    disabled={Boolean(busyAction)}
                    onClick={() => void onRebuildStoryboard()}
                    className="px-3 py-2 rounded-xl bg-white/5 hover:bg-white/10 border border-white/15 text-xs font-mono text-white/85 flex items-center gap-1.5"
                    title="Re-escribir escenas con IA"
                >
                    <Sparkles className="w-3.5 h-3.5 text-purple-300" />
                    Re-armar Escenas IA
                </button>

                {selectedProject.output_mp4 && onScheduleResult && (
                    <button
                        onClick={() => onScheduleResult(selectedProject.title, selectedProject.platform)}
                        className="px-3 py-2 rounded-xl bg-pink-500/20 border border-pink-400/35 text-pink-200 font-mono text-xs flex items-center gap-1.5 hover:bg-pink-500/30"
                    >
                        <Calendar className="w-3.5 h-3.5" />
                        Agendar en Creator
                    </button>
                )}
            </div>
        </div>

        <FallbacksAppliedBanner fallbacks={selectedProject.fallbacks_applied} />

        <div className="pt-2 border-t border-white/10 flex flex-wrap items-center justify-between gap-2">
            <button
                type="button"
                onClick={() => setShowProjectAdvanced((v) => !v)}
                className="text-[11px] font-mono text-white/60 hover:text-aegis-cyan flex items-center gap-1.5"
            >
                <Settings2 className="w-3.5 h-3.5" />
                {showProjectAdvanced ? 'Ocultar motores avanzados' : 'Configurar motores avanzados (opcional)'}
                {showProjectAdvanced ? <ChevronUp className="w-3 h-3" /> : <ChevronDown className="w-3 h-3" />}
            </button>
        </div>

        <EngineSelectorGrid
            selectedProject={selectedProject}
            showProjectAdvanced={showProjectAdvanced}
            filteredVoices={filteredVoices}
            readiness={readiness}
            runtime={runtime}
            onUpdateProjectEngines={onUpdateProjectEngines}
        />
    </div>
);
