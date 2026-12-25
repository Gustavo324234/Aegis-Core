import React, { useEffect, useState, useCallback } from 'react';
import { GitPullRequest, ExternalLink, CheckCircle2, AlertCircle, Save, Loader2 } from 'lucide-react';

interface WorkspaceConfigDto {
    github_token_status: string | null;
    project_root: string | null;
    github_repo: string | null;
    pr_merge_mode: string;
    pr_auto_fix_ci: boolean;
}

export const WorkspaceGitHubCard: React.FC<{ tenantId: string; sessionKey: string }> = ({
    tenantId,
    sessionKey,
}) => {
    const [projectRoot, setProjectRoot] = useState('');
    const [githubRepo, setGithubRepo] = useState('');
    const [githubToken, setGithubToken] = useState('');
    const [tokenConfigured, setTokenConfigured] = useState(false);
    const [loading, setLoading] = useState(true);
    const [saving, setSaving] = useState(false);
    const [feedback, setFeedback] = useState<{ kind: 'ok' | 'err'; text: string } | null>(null);

    const headers = useCallback(
        () => ({
            'Content-Type': 'application/json',
            'x-citadel-tenant': tenantId,
            'x-citadel-key': sessionKey,
        }),
        [tenantId, sessionKey],
    );

    const loadConfig = useCallback(async () => {
        setLoading(true);
        try {
            const res = await fetch('/api/workspace/config', { headers: headers() });
            if (res.ok) {
                const data: WorkspaceConfigDto = await res.json();
                setProjectRoot(data.project_root ?? '');
                setGithubRepo(data.github_repo ?? '');
                setTokenConfigured(data.github_token_status === 'configured');
            }
        } catch (err) {
            console.error('Failed to load workspace config:', err);
        } finally {
            setLoading(false);
        }
    }, [headers]);

    useEffect(() => {
        loadConfig();
    }, [loadConfig]);

    const saveKey = async (key: string, value: string) => {
        const res = await fetch('/api/workspace/config', {
            method: 'POST',
            headers: headers(),
            body: JSON.stringify({ key, value }),
        });
        if (!res.ok) {
            const text = await res.text().catch(() => res.statusText);
            throw new Error(text || `Error al guardar ${key}`);
        }
    };

    const handleSave = async (e: React.FormEvent) => {
        e.preventDefault();
        setSaving(true);
        setFeedback(null);
        try {
            await saveKey('project_root', projectRoot.trim());
            await saveKey('github_repo', githubRepo.trim());
            if (githubToken.trim()) {
                await saveKey('github_token', githubToken.trim());
                setGithubToken('');
                setTokenConfigured(true);
            }
            setFeedback({
                kind: 'ok',
                text: 'Configuración de Workspace y GitHub guardada de forma cifrada.',
            });
        } catch (err) {
            setFeedback({
                kind: 'err',
                text: err instanceof Error ? err.message : 'No se pudo guardar la configuración.',
            });
        } finally {
            setSaving(false);
        }
    };

    return (
        <div className="p-4 rounded-xl bg-white/[0.03] border border-white/10 space-y-4">
            <div className="flex flex-wrap items-start justify-between gap-3">
                <div className="space-y-1">
                    <div className="flex items-center gap-2 text-sm font-mono text-white">
                        <GitPullRequest className="w-4 h-4 text-aegis-cyan" />
                        <span>Workspace y GitHub (Agentes de Código)</span>
                    </div>
                    <p className="text-xs text-white/55 max-w-xl">
                        Define el repositorio local para que los agentes editen código en ramas
                        separadas, firmen con <code className="text-aegis-cyan">Co-Authored-By: Aegis OS &lt;aegisos@orioncrea.com&gt;</code>{' '}
                        (aparece en Contributors sin permisos de colaborador) y abran Pull Requests
                        sin tocar <code className="text-aegis-cyan">main</code>.
                    </p>
                </div>
                <span
                    className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full text-[11px] font-mono border ${
                        tokenConfigured
                            ? 'bg-emerald-500/15 text-emerald-300 border-emerald-500/30'
                            : 'bg-amber-500/15 text-amber-300 border-amber-500/30'
                    }`}
                >
                    {tokenConfigured ? (
                        <>
                            <CheckCircle2 className="w-3.5 h-3.5" />
                            GitHub Token: Configurado
                        </>
                    ) : (
                        <>
                            <AlertCircle className="w-3.5 h-3.5" />
                            GitHub Token: No configurado
                        </>
                    )}
                </span>
            </div>

            {loading ? (
                <div className="flex items-center gap-2 text-xs text-white/50 py-3">
                    <Loader2 className="w-4 h-4 animate-spin" />
                    Cargando configuración…
                </div>
            ) : (
                <form onSubmit={handleSave} className="space-y-3">
                    <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
                        <label className="space-y-1 block">
                            <span className="text-[11px] font-mono text-white/60 uppercase">
                                Ruta local del repositorio
                            </span>
                            <input
                                type="text"
                                value={projectRoot}
                                onChange={(e) => setProjectRoot(e.target.value)}
                                placeholder="E:\Aegis\Aegis-Core"
                                className="w-full px-3 py-2 rounded-lg bg-black/50 border border-white/15 text-xs font-mono text-white placeholder:text-white/30 focus:outline-none focus:border-aegis-cyan/60"
                            />
                        </label>
                        <label className="space-y-1 block">
                            <span className="text-[11px] font-mono text-white/60 uppercase">
                                Repositorio GitHub (owner/repo)
                            </span>
                            <input
                                type="text"
                                value={githubRepo}
                                onChange={(e) => setGithubRepo(e.target.value)}
                                placeholder="Gustavo324234/Aegis-Core"
                                className="w-full px-3 py-2 rounded-lg bg-black/50 border border-white/15 text-xs font-mono text-white placeholder:text-white/30 focus:outline-none focus:border-aegis-cyan/60"
                            />
                        </label>
                    </div>

                    <div className="space-y-1.5">
                        <div className="flex flex-wrap items-center justify-between gap-2">
                            <span className="text-[11px] font-mono text-white/60 uppercase">
                                Token PAT de GitHub (cifrado en SQLCipher)
                            </span>
                            <a
                                href="https://github.com/settings/personal-access-tokens/new"
                                target="_blank"
                                rel="noreferrer"
                                className="inline-flex items-center gap-1 text-[11px] font-mono text-aegis-cyan hover:underline"
                            >
                                Crear Token PAT en GitHub
                                <ExternalLink className="w-3 h-3" />
                            </a>
                        </div>
                        <input
                            type="password"
                            value={githubToken}
                            onChange={(e) => setGithubToken(e.target.value)}
                            placeholder={
                                tokenConfigured
                                    ? 'Dejá vacío para conservar el token actual, o pegá uno nuevo'
                                    : 'github_pat_...'
                            }
                            className="w-full px-3 py-2 rounded-lg bg-black/50 border border-white/15 text-xs font-mono text-white placeholder:text-white/30 focus:outline-none focus:border-aegis-cyan/60"
                        />
                        <p className="text-[11px] text-white/45 leading-relaxed">
                            <strong className="text-white/70">Opcional:</strong> si ya tenés Git y{' '}
                            <code className="text-white/70">gh</code> autenticados en tu PC, Aegis
                            pushea y abre el PR usando tu sesión local sin token. Si preferís usar
                            la API de GitHub directamente, pegá un PAT con permisos{' '}
                            <strong className="text-white/70">Contents</strong> y{' '}
                            <strong className="text-white/70">Pull requests (Read and write)</strong>.
                        </p>
                    </div>

                    {feedback && (
                        <div
                            className={`px-3 py-2 rounded-lg text-xs border ${
                                feedback.kind === 'ok'
                                    ? 'bg-emerald-500/10 border-emerald-500/30 text-emerald-300'
                                    : 'bg-rose-500/10 border-rose-500/30 text-rose-300'
                            }`}
                        >
                            {feedback.text}
                        </div>
                    )}

                    <div className="flex justify-end">
                        <button
                            type="submit"
                            disabled={saving}
                            className="inline-flex items-center gap-2 px-3.5 py-2 rounded-lg bg-aegis-cyan/20 hover:bg-aegis-cyan/30 text-aegis-cyan border border-aegis-cyan/40 text-xs font-mono transition-colors disabled:opacity-50"
                        >
                            {saving ? (
                                <Loader2 className="w-3.5 h-3.5 animate-spin" />
                            ) : (
                                <Save className="w-3.5 h-3.5" />
                            )}
                            Guardar configuración
                        </button>
                    </div>
                </form>
            )}
        </div>
    );
};
