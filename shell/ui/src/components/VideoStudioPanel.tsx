import React, { useState, useEffect, useCallback } from 'react';
import { Film, Sparkles, Plus, Trash2, Settings2, Cpu, RefreshCw, CheckCircle2, AlertTriangle, Loader2, Wrench } from 'lucide-react';
import {
    VideoProgressEvt,
    VideoProject,
    VideoScene,
    VideoStudioPanelProps,
    VideoStudioStatus,
} from './video_studio/types';
import {
    FinalVideoPlayer,
    VideoCapabilityAdvisorCard,
} from './video_studio/MediaPreviews';
import { RenderProgressBar } from './video_studio/RenderProgressBar';
import { ProviderConfigDrawer } from './video_studio/ProviderConfigDrawer';
import { CreateProjectDrawer } from './video_studio/CreateProjectDrawer';
import { ProjectHeaderCard } from './video_studio/ProjectHeaderCard';
import { SceneListEditor } from './video_studio/SceneListEditor';

export type { VideoScene, VideoProject };
export { ChatVideoResultCard } from './video_studio/ChatVideoResultCard';

export const VideoStudioPanel: React.FC<VideoStudioPanelProps> = ({
    tenantId,
    sessionKey,
    pendingCreatorScriptId,
    onConsumePendingScript,
    targetProjectId,
    onConsumeTargetProject,
    onScheduleResult,
    onAskAegis,
}) => {
    const [studioStatus, setStudioStatus] = useState<VideoStudioStatus | null>(null);
    const [projects, setProjects] = useState<VideoProject[]>([]);
    const [selectedProjectId, setSelectedProjectId] = useState<string | null>(null);
    const [loading, setLoading] = useState(false);
    const [busyAction, setBusyAction] = useState<string | null>(null);
    const [errorBanner, setErrorBanner] = useState<string | null>(null);
    const [progressEvt, setProgressEvt] = useState<VideoProgressEvt | null>(null);
    const [showConfigModal, setShowConfigModal] = useState(false);
    const [showCreateForm, setShowCreateForm] = useState(false);
    const [showPcAdvisor, setShowPcAdvisor] = useState(false);
    const [showCreateAdvanced, setShowCreateAdvanced] = useState(false);
    const [showProjectAdvanced, setShowProjectAdvanced] = useState(false);

    // Create form states
    const [newTitle, setNewTitle] = useState('');
    const [newPrompt, setNewPrompt] = useState('');
    const [newScriptId, setNewScriptId] = useState('');
    const [newAspect, setNewAspect] = useState('9:16');
    const [newPreset, setNewPreset] = useState('auto');
    const [useAiStoryboard, setUseAiStoryboard] = useState(true);

    // Engine Settings Drawer state
    const [cfgPexelsKey, setCfgPexelsKey] = useState('');
    const [cfgElevenKey, setCfgElevenKey] = useState('');
    const [cfgLocalImageUrl, setCfgLocalImageUrl] = useState('');
    const [cfgLocalImageMode, setCfgLocalImageMode] = useState('auto');
    const [cfgLocalVideoUrl, setCfgLocalVideoUrl] = useState('');
    const [cfgLocalTtsUrl, setCfgLocalTtsUrl] = useState('');


    const apiFetch = useCallback(
        async (path: string, init: RequestInit = {}) => {
            if (!tenantId || !sessionKey) throw new Error('Sesión no iniciada');
            const headers: Record<string, string> = {
                'x-citadel-tenant': tenantId,
                'x-citadel-key': sessionKey,
                ...(init.body && !(init.body instanceof FormData)
                    ? { 'Content-Type': 'application/json' }
                    : {}),
            };
            const res = await fetch(path, { ...init, headers: { ...headers, ...(init.headers as Record<string, string> | undefined) } });
            const json = await res.json().catch(() => ({}));
            if (!res.ok) {
                throw new Error(json?.error || json?.message || `Error HTTP ${res.status}`);
            }
            return json;
        },
        [tenantId, sessionKey],
    );

    const loadAll = useCallback(async () => {
        if (!tenantId || !sessionKey) return;
        setLoading(true);
        try {
            const [stRes, projRes] = await Promise.all([
                apiFetch('/api/video/status'),
                apiFetch('/api/video/projects'),
            ]);
            if (stRes?.status) {
                setStudioStatus(stRes.status);
                setCfgLocalImageUrl(stRes.status.config?.local_image_url || '');
                setCfgLocalImageMode(stRes.status.config?.local_image_mode || 'auto');
                setCfgLocalVideoUrl(stRes.status.config?.local_video_url || '');
                setCfgLocalTtsUrl(stRes.status.config?.local_tts_url || '');
                if (stRes.status.active_install && !stRes.status.active_install.done) {
                    setProgressEvt(stRes.status.active_install);
                }
            }
            if (Array.isArray(projRes?.projects)) {
                setProjects(projRes.projects);
                setSelectedProjectId((prev) => {
                    if (prev && projRes.projects.some((p: VideoProject) => p.id === prev)) return prev;
                    return projRes.projects[0]?.id ?? null;
                });
            }
        } catch (err) {
            setErrorBanner(err instanceof Error ? err.message : String(err));
        } finally {
            setLoading(false);
        }
    }, [tenantId, sessionKey, apiFetch]);

    useEffect(() => {
        void loadAll();
    }, [loadAll]);

    // Handle 1-click Creator Studio -> Video Studio bridge script handoff
    useEffect(() => {
        if (pendingCreatorScriptId && studioStatus) {
            const found = studioStatus.creator_scripts.find((s) => s.id === pendingCreatorScriptId);
            setNewScriptId(pendingCreatorScriptId);
            if (found) {
                setNewTitle(found.title);
                setNewAspect(found.platform === 'youtube' ? '16:9' : '9:16');
                setNewPrompt('');
            }
            setShowCreateForm(true);
            onConsumePendingScript?.();
        }
    }, [pendingCreatorScriptId, studioStatus, onConsumePendingScript]);

    useEffect(() => {
        if (targetProjectId && projects.some((p) => p.id === targetProjectId)) {
            setSelectedProjectId(targetProjectId);
            onConsumeTargetProject?.();
        }
    }, [targetProjectId, projects, onConsumeTargetProject]);

    // Live WebSocket updates
    useEffect(() => {
        const onProgress = (e: Event) => {
            const detail = (e as CustomEvent<VideoProgressEvt>).detail;
            if (!detail) return;
            setProgressEvt(detail);
            if (detail.error) {
                setErrorBanner(detail.error);
            }
            if (detail.done) {
                void loadAll();
            }
        };
        const onModulesUpdated = () => {
            void loadAll();
        };
        window.addEventListener('aegis-video-progress', onProgress);
        window.addEventListener('aegis-modules-updated', onModulesUpdated);
        return () => {
            window.removeEventListener('aegis-video-progress', onProgress);
            window.removeEventListener('aegis-modules-updated', onModulesUpdated);
        };
    }, [loadAll]);

    const selectedProject = projects.find((p) => p.id === selectedProjectId) ?? null;

    const handleInstallRuntime = async () => {
        setErrorBanner(null);
        setBusyAction('install');
        try {
            const res = await apiFetch('/api/video/dependencies/install', {
                method: 'POST',
                body: JSON.stringify({ force: false }),
            });
            setProgressEvt({
                project_id: '_runtime',
                stage: 'install_runtime',
                progress: 0.05,
                message: res.message || 'Instalando motor multimedia...',
                done: false,
            });
        } catch (err) {
            setErrorBanner(err instanceof Error ? err.message : String(err));
        } finally {
            setBusyAction(null);
        }
    };

    const handleCreateProject = async (autoRender = true) => {
        setErrorBanner(null);
        setBusyAction('create');
        try {
            const res = await apiFetch('/api/video/projects', {
                method: 'POST',
                body: JSON.stringify({
                    title: newTitle.trim() || 'Nuevo Video IA',
                    prompt: newPrompt.trim(),
                    creator_script_id: newScriptId || null,
                    aspect_ratio: newAspect,
                    preset: newPreset,
                    use_ai_storyboard: useAiStoryboard && !newScriptId,
                    auto_render: autoRender,
                }),
            });
            if (res?.project?.id) {
                setSelectedProjectId(res.project.id);
                setShowCreateForm(false);
                setNewTitle('');
                setNewPrompt('');
                setNewScriptId('');
                if (autoRender) {
                    setProgressEvt({
                        project_id: res.project.id,
                        stage: 'render_mp4',
                        progress: 0.05,
                        message: 'Produciendo escenas, locución y exportación MP4...',
                        done: false,
                    });
                }
            }
            await loadAll();
        } catch (err) {
            setErrorBanner(err instanceof Error ? err.message : String(err));
        } finally {
            setBusyAction(null);
        }
    };

    const handleUpdateProjectEngines = async (patch: Record<string, string>) => {
        if (!selectedProject) return;
        setErrorBanner(null);
        setBusyAction('engines');
        try {
            const res = await apiFetch(`/api/video/projects/${selectedProject.id}/engines`, {
                method: 'POST',
                body: JSON.stringify(patch),
            });
            if (res?.project) {
                setProjects((prev) => prev.map((p) => (p.id === res.project.id ? res.project : p)));
            }
        } catch (err) {
            setErrorBanner(err instanceof Error ? err.message : String(err));
        } finally {
            setBusyAction(null);
        }
    };

    const handleSaveConfig = async () => {
        setErrorBanner(null);
        setBusyAction('config');
        try {
            await apiFetch('/api/video/config', {
                method: 'POST',
                body: JSON.stringify({
                    ...(cfgPexelsKey.trim() ? { pexels_api_key: cfgPexelsKey.trim() } : {}),
                    ...(cfgElevenKey.trim() ? { elevenlabs_api_key: cfgElevenKey.trim() } : {}),
                    local_image_url: cfgLocalImageUrl.trim(),
                    local_image_mode: cfgLocalImageMode,
                    local_video_url: cfgLocalVideoUrl.trim(),
                    local_tts_url: cfgLocalTtsUrl.trim(),
                }),
            });
            setCfgPexelsKey('');
            setCfgElevenKey('');
            setShowConfigModal(false);
            await loadAll();
        } catch (err) {
            setErrorBanner(err instanceof Error ? err.message : String(err));
        } finally {
            setBusyAction(null);
        }
    };

    const handleGenerateAssets = async (sceneId?: string) => {
        if (!selectedProject) return;
        setErrorBanner(null);
        setBusyAction(sceneId ? `gen-${sceneId}` : 'gen-all');
        try {
            await apiFetch(`/api/video/projects/${selectedProject.id}/generate-assets`, {
                method: 'POST',
                body: JSON.stringify({ scene_id: sceneId ?? null }),
            });
            setProgressEvt({
                project_id: selectedProject.id,
                stage: 'generate_assets',
                progress: 0.05,
                message: sceneId ? 'Regenerando escena...' : 'Generando voz y visuales...',
                done: false,
            });
        } catch (err) {
            setErrorBanner(err instanceof Error ? err.message : String(err));
        } finally {
            setBusyAction(null);
        }
    };

    const handleRenderMp4 = async () => {
        if (!selectedProject) return;
        setErrorBanner(null);
        setBusyAction('render');
        try {
            await apiFetch(`/api/video/projects/${selectedProject.id}/render`, {
                method: 'POST',
                body: JSON.stringify({ auto_generate_missing: true }),
            });
            setProgressEvt({
                project_id: selectedProject.id,
                stage: 'render_mp4',
                progress: 0.05,
                message: 'Preparando FFmpeg y exportación MP4...',
                done: false,
            });
        } catch (err) {
            setErrorBanner(err instanceof Error ? err.message : String(err));
        } finally {
            setBusyAction(null);
        }
    };

    const handleUploadSceneMedia = async (sceneId: string, file: File) => {
        if (!selectedProject) return;
        setErrorBanner(null);
        setBusyAction(`up-${sceneId}`);
        try {
            const fd = new FormData();
            fd.append('file', file);
            await apiFetch(`/api/video/projects/${selectedProject.id}/scenes/${sceneId}/media`, {
                method: 'POST',
                body: fd,
            });
            await loadAll();
        } catch (err) {
            setErrorBanner(err instanceof Error ? err.message : String(err));
        } finally {
            setBusyAction(null);
        }
    };

    const handleManageScene = async (payload: Record<string, unknown>) => {
        if (!selectedProject) return;
        setErrorBanner(null);
        setBusyAction('scene');
        try {
            const res = await apiFetch(`/api/video/projects/${selectedProject.id}/scenes`, {
                method: 'POST',
                body: JSON.stringify(payload),
            });
            if (res?.project) {
                setProjects((prev) => prev.map((p) => (p.id === res.project.id ? res.project : p)));
            }
        } catch (err) {
            setErrorBanner(err instanceof Error ? err.message : String(err));
        } finally {
            setBusyAction(null);
        }
    };

    const readiness = studioStatus?.providers;
    const runtime = studioStatus?.runtime;

    const handleRebuildStoryboard = async () => {
        if (!selectedProject) return;
        setBusyAction('storyboard');
        try {
            const res = await apiFetch(
                `/api/video/projects/${selectedProject.id}/storyboard`,
                { method: 'POST', body: JSON.stringify({}) },
            );
            if (res?.project) {
                setProjects((prev) =>
                    prev.map((p) => (p.id === res.project.id ? res.project : p)),
                );
            }
        } catch (e) {
            setErrorBanner(e instanceof Error ? e.message : String(e));
        } finally {
            setBusyAction(null);
        }
    };

    const filteredVoices = (studioStatus?.voices || []).filter((v) => {
        if (!selectedProject) return v.engine === 'edge_tts';
        if (selectedProject.voice_engine === 'edge_tts') return v.engine === 'edge_tts';
        if (selectedProject.voice_engine === 'gemini_tts') return v.engine === 'gemini_tts';
        if (selectedProject.voice_engine === 'openai_tts') return v.engine === 'openai_tts';
        if (selectedProject.voice_engine === 'elevenlabs') return v.engine === 'elevenlabs';
        return true;
    });

    return (
        <div className="space-y-5">
            {/* Top Status & Auto-Install Runtime Banner */}
            <div className="p-4 rounded-2xl bg-white/[0.03] border border-white/10 flex flex-col lg:flex-row lg:items-center justify-between gap-4">
                <div className="space-y-1">
                    <div className="flex flex-wrap items-center gap-2">
                        <span className="px-2.5 py-0.5 rounded-full text-[10px] font-mono bg-purple-500/20 text-purple-200 border border-purple-400/30 uppercase">
                            Motor Multimedia
                        </span>
                        {runtime?.ready_for_free_video ? (
                            <span className="flex items-center gap-1.5 text-xs font-mono text-emerald-300">
                                <CheckCircle2 className="w-3.5 h-3.5" />
                                FFmpeg + Edge-TTS + Gráficos HD Listos ({runtime.ffmpeg_source})
                            </span>
                        ) : (
                            <span className="flex items-center gap-1.5 text-xs font-mono text-amber-300">
                                <Wrench className="w-3.5 h-3.5" />
                                Motor portable pendiente (se instala automáticamente al usar o con 1 clic)
                            </span>
                        )}
                    </div>
                    <p className="text-[11px] text-white/55">
                        <strong>FFmpeg</strong> edita, une clips y quema subtítulos a MP4 · <strong>Edge-TTS</strong> genera voces neuronales gratis · también podés combinar <strong>Gemini Veo/Imagen, OpenAI, ElevenLabs, Pexels o IA Local</strong>.
                    </p>
                </div>

                <div className="flex flex-wrap items-center gap-2 shrink-0">
                    {!runtime?.ready_for_free_video && (
                        <button
                            disabled={busyAction === 'install'}
                            onClick={() => void handleInstallRuntime()}
                            className="px-3.5 py-2 rounded-xl bg-amber-400 hover:bg-amber-300 text-black font-mono text-xs font-bold flex items-center gap-1.5"
                        >
                            {busyAction === 'install' ? (
                                <Loader2 className="w-3.5 h-3.5 animate-spin" />
                            ) : (
                                <Wrench className="w-3.5 h-3.5" />
                            )}
                            Instalar Motor Automático
                        </button>
                    )}
                    <button
                        onClick={() => setShowPcAdvisor((v) => !v)}
                        className={`px-3.5 py-2 rounded-xl border text-xs font-mono flex items-center gap-1.5 ${
                            showPcAdvisor
                                ? 'bg-aegis-cyan/15 border-aegis-cyan/45 text-aegis-cyan'
                                : 'bg-white/5 hover:bg-white/10 border-white/15 text-white'
                        }`}
                    >
                        <Cpu className="w-3.5 h-3.5 text-aegis-cyan" />
                        Diagnóstico PC & APIs
                    </button>
                    <button
                        onClick={() => setShowConfigModal((v) => !v)}
                        className="px-3.5 py-2 rounded-xl bg-white/5 hover:bg-white/10 border border-white/15 text-xs font-mono text-white flex items-center gap-1.5"
                    >
                        <Settings2 className="w-3.5 h-3.5 text-aegis-cyan" />
                        Claves & IA Local
                    </button>
                    <button
                        onClick={() => setShowCreateForm((v) => !v)}
                        className="px-3.5 py-2 rounded-xl bg-gradient-to-r from-purple-500 to-aegis-cyan text-black font-mono text-xs font-bold flex items-center gap-1.5 hover:opacity-90"
                    >
                        <Plus className="w-3.5 h-3.5" />
                        Nuevo Video IA
                    </button>
                </div>
            </div>

            {showPcAdvisor && studioStatus?.advisor && (
                <VideoCapabilityAdvisorCard advisor={studioStatus.advisor} />
            )}

            {errorBanner && (
                <div className="p-3 rounded-xl bg-red-500/15 border border-red-400/30 flex items-center justify-between text-xs font-mono text-red-200">
                    <span className="flex items-center gap-2">
                        <AlertTriangle className="w-4 h-4 text-red-400 shrink-0" />
                        {errorBanner}
                    </span>
                    <button onClick={() => setErrorBanner(null)} className="text-white/60 hover:text-white">
                        ✕
                    </button>
                </div>
            )}

            {/* Live WebSocket Progress Bar */}
            {progressEvt && !progressEvt.done && <RenderProgressBar progressEvt={progressEvt} />}

            {/* Settings Drawer */}
            {showConfigModal && (
                <ProviderConfigDrawer
                    studioStatus={studioStatus}
                    cfgPexelsKey={cfgPexelsKey}
                    setCfgPexelsKey={setCfgPexelsKey}
                    cfgElevenKey={cfgElevenKey}
                    setCfgElevenKey={setCfgElevenKey}
                    cfgLocalImageUrl={cfgLocalImageUrl}
                    setCfgLocalImageUrl={setCfgLocalImageUrl}
                    cfgLocalImageMode={cfgLocalImageMode}
                    setCfgLocalImageMode={setCfgLocalImageMode}
                    cfgLocalTtsUrl={cfgLocalTtsUrl}
                    setCfgLocalTtsUrl={setCfgLocalTtsUrl}
                    cfgLocalVideoUrl={cfgLocalVideoUrl}
                    setCfgLocalVideoUrl={setCfgLocalVideoUrl}
                    busyAction={busyAction}
                    onSaveConfig={handleSaveConfig}
                    onClose={() => setShowConfigModal(false)}
                />
            )}

            {/* Create New Project Drawer */}
            {showCreateForm && (
                <CreateProjectDrawer
                    studioStatus={studioStatus}
                    newScriptId={newScriptId}
                    setNewScriptId={setNewScriptId}
                    newTitle={newTitle}
                    setNewTitle={setNewTitle}
                    newPrompt={newPrompt}
                    setNewPrompt={setNewPrompt}
                    newAspect={newAspect}
                    setNewAspect={setNewAspect}
                    newPreset={newPreset}
                    setNewPreset={setNewPreset}
                    useAiStoryboard={useAiStoryboard}
                    setUseAiStoryboard={setUseAiStoryboard}
                    showCreateAdvanced={showCreateAdvanced}
                    setShowCreateAdvanced={setShowCreateAdvanced}
                    busyAction={busyAction}
                    onCreateProject={handleCreateProject}
                    onClose={() => setShowCreateForm(false)}
                />
            )}

            {/* Main Workspace: Project List + Storyboard & Universal Engine Selector */}
            <div className="grid grid-cols-1 lg:grid-cols-12 gap-5">
                {/* Left Sidebar: Projects */}
                <div className="lg:col-span-3 space-y-2.5">
                    <div className="flex items-center justify-between">
                        <h4 className="text-xs font-mono uppercase tracking-wider text-white/50 font-bold">
                            Proyectos ({projects.length})
                        </h4>
                        <button
                            onClick={() => void loadAll()}
                            className="p-1 text-white/40 hover:text-white"
                            title="Actualizar"
                        >
                            <RefreshCw className={`w-3.5 h-3.5 ${loading ? 'animate-spin' : ''}`} />
                        </button>
                    </div>

                    {projects.length === 0 ? (
                        <div className="p-5 rounded-xl border border-dashed border-white/15 text-center space-y-2">
                            <Film className="w-6 h-6 text-purple-300/60 mx-auto" />
                            <p className="text-xs text-white/55">
                                Creá tu primer video IA con "+ Nuevo Video IA" o importá un guion desde Creator Studio.
                            </p>
                        </div>
                    ) : (
                        <div className="space-y-2">
                            {projects.map((p) => {
                                const active = p.id === selectedProjectId;
                                return (
                                    <div
                                        key={p.id}
                                        onClick={() => setSelectedProjectId(p.id)}
                                        className={`p-3 rounded-xl border cursor-pointer transition-all space-y-1 ${
                                            active
                                                ? 'bg-purple-500/15 border-purple-400/50 text-white'
                                                : 'bg-white/[0.02] border-white/10 text-white/70 hover:border-white/25'
                                        }`}
                                    >
                                        <div className="flex items-start justify-between gap-2">
                                            <span className="text-xs font-bold line-clamp-2">{p.title}</span>
                                            <button
                                                onClick={async (e) => {
                                                    e.stopPropagation();
                                                    await apiFetch(`/api/video/projects/${p.id}`, { method: 'DELETE' });
                                                    await loadAll();
                                                }}
                                                className="text-white/30 hover:text-red-400 shrink-0"
                                                title="Eliminar proyecto"
                                            >
                                                <Trash2 className="w-3.5 h-3.5" />
                                            </button>
                                        </div>
                                        <div className="flex flex-wrap items-center gap-1.5 text-[10px] font-mono">
                                            <span className="px-1.5 py-0.5 rounded bg-black/50 text-aegis-cyan">
                                                {p.aspect_ratio}
                                            </span>
                                            <span className="px-1.5 py-0.5 rounded bg-black/50 text-white/50">
                                                {p.scenes.length} escenas
                                            </span>
                                            <span
                                                className={`px-1.5 py-0.5 rounded ${
                                                    p.status === 'rendered'
                                                        ? 'bg-emerald-500/20 text-emerald-300'
                                                        : p.status === 'error'
                                                          ? 'bg-red-500/20 text-red-300'
                                                          : 'bg-white/10 text-white/60'
                                                }`}
                                            >
                                                {p.status}
                                            </span>
                                        </div>
                                    </div>
                                );
                            })}
                        </div>
                    )}
                </div>

                {/* Right Pane: Selected Project Studio */}
                <div className="lg:col-span-9 space-y-5">
                    {!selectedProject ? (
                        <div className="p-10 rounded-2xl border border-dashed border-white/15 text-center space-y-3">
                            <Sparkles className="w-8 h-8 text-purple-300 mx-auto opacity-75" />
                            <h3 className="text-sm font-bold text-white">
                                Elegí o creá un proyecto para empezar a producir video con IA
                            </h3>
                            <p className="text-xs text-white/55 max-w-lg mx-auto">
                                Podés empezar 100% gratis con <strong>Edge-TTS + Placas Animadas HD</strong>, usar tus claves de <strong>Gemini Veo / Imagen / OpenAI / ElevenLabs</strong>, o apuntar a tu servidor de <strong>IA Local (ComfyUI/A1111)</strong>.
                            </p>
                            {onAskAegis && (
                                <button
                                    onClick={() =>
                                        onAskAegis(
                                            'Usando Aegis Video Studio, creame un proyecto de video vertical 9:16 de 4 escenas explicando las ventajas de usar un asistente IA privado como Aegis, usando el preset gratuito.',
                                        )
                                    }
                                    className="px-4 py-2 rounded-xl bg-purple-500/25 border border-purple-400/40 text-purple-100 text-xs font-mono inline-flex items-center gap-2 hover:bg-purple-500/35"
                                >
                                    <Sparkles className="w-3.5 h-3.5" />
                                    O pedile a Aegis por Chat que arme uno ahora
                                </button>
                            )}
                        </div>
                    ) : (
                        <>
                            <ProjectHeaderCard
                                selectedProject={selectedProject}
                                busyAction={busyAction}
                                showProjectAdvanced={showProjectAdvanced}
                                setShowProjectAdvanced={setShowProjectAdvanced}
                                filteredVoices={filteredVoices}
                                readiness={readiness}
                                runtime={runtime}
                                onRenderMp4={handleRenderMp4}
                                onGenerateAssets={handleGenerateAssets}
                                onRebuildStoryboard={handleRebuildStoryboard}
                                onUpdateProjectEngines={handleUpdateProjectEngines}
                                onScheduleResult={onScheduleResult}
                            />

                            {/* Final Exported Player */}
                            <FinalVideoPlayer
                                project={selectedProject}
                                tenantId={tenantId}
                                sessionKey={sessionKey}
                            />

                            <SceneListEditor
                                selectedProject={selectedProject}
                                tenantId={tenantId}
                                sessionKey={sessionKey}
                                busyAction={busyAction}
                                onGenerateAssets={handleGenerateAssets}
                                onManageScene={handleManageScene}
                                onUploadSceneMedia={handleUploadSceneMedia}
                            />
                        </>
                    )}
                </div>
            </div>
        </div>
    );
};
