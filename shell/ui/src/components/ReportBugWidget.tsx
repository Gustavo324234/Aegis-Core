import React, { useState } from 'react';
import { Bug, X, Send, Download, CheckCircle2 } from 'lucide-react';
import { useAegisStore } from '../store/useAegisStore';
import { apiPost } from '../utils/apiClient';
import { getRecentClientErrors } from '../utils/clientDiagnostics';

const CATEGORIES = [
    { id: 'chat', label: 'Chat / Respuesta' },
    { id: 'voice', label: 'Voz / Audio' },
    { id: 'ui', label: 'Pantalla / UI' },
    { id: 'code', label: 'Código / PR' },
] as const;

interface ReportResponse {
    report_id: string;
    saved_locally: boolean;
    forwarded: boolean;
    issue_url?: string | null;
    bundle: Record<string, unknown>;
}

function downloadJsonFile(data: unknown, filename: string): void {
    const blob = new Blob([JSON.stringify(data, null, 2)], { type: 'application/json' });
    const url = URL.createObjectURL(blob);
    const link = document.createElement('a');
    link.href = url;
    link.download = filename;
    document.body.appendChild(link);
    link.click();
    link.remove();
    URL.revokeObjectURL(url);
}

export const ReportBugWidget: React.FC = () => {
    const tenantId = useAegisStore((s) => s.tenantId);
    const sessionKey = useAegisStore((s) => s.sessionKey);
    const currentView = useAegisStore((s) => s.currentView);

    const [open, setOpen] = useState(false);
    const [category, setCategory] = useState<string>('chat');
    const [description, setDescription] = useState('');
    const [includeLogs, setIncludeLogs] = useState(true);
    const [submitting, setSubmitting] = useState(false);
    const [errorMsg, setErrorMsg] = useState<string | null>(null);
    const [sentResult, setSentResult] = useState<ReportResponse | null>(null);

    const resetAndClose = () => {
        setOpen(false);
        setErrorMsg(null);
        setSentResult(null);
        setDescription('');
    };

    const handleSend = async () => {
        if (!description.trim()) {
            setErrorMsg('Contanos brevemente qué pasó antes de enviar.');
            return;
        }
        setSubmitting(true);
        setErrorMsg(null);
        try {
            const payload = {
                category,
                description: description.trim(),
                current_view: currentView,
                user_agent: typeof navigator !== 'undefined' ? navigator.userAgent : '',
                client_errors: includeLogs ? getRecentClientErrors() : [],
                include_server_logs: includeLogs,
            };
            const res = await apiPost<ReportResponse>('/api/system/diagnostics/report', payload, {
                auth: { tenantId, sessionKey },
            });
            setSentResult(res);
        } catch (err) {
            setErrorMsg(
                err instanceof Error ? err.message : 'No se pudo enviar el reporte. Podés descargarlo en .json.',
            );
        } finally {
            setSubmitting(false);
        }
    };

    const handleDownload = () => {
        const ts = new Date().toISOString().replace(/[:.]/g, '-').slice(0, 19);
        const name = sentResult?.report_id
            ? `aegis-report-${sentResult.report_id}.json`
            : `aegis-report-${ts}.json`;
        const data = sentResult?.bundle ?? {
            created_at: new Date().toISOString(),
            tenant_id: tenantId,
            category,
            description: description.trim(),
            current_view: currentView,
            user_agent: typeof navigator !== 'undefined' ? navigator.userAgent : '',
            client_errors: includeLogs ? getRecentClientErrors() : [],
        };
        downloadJsonFile(data, name);
    };

    return (
        <>
            <button
                type="button"
                onClick={() => setOpen(true)}
                title="Reportar problema"
                className="fixed bottom-4 right-4 z-40 flex items-center gap-1.5 rounded-full border border-white/15 bg-zinc-900/90 px-3 py-1.5 text-xs font-medium text-zinc-200 shadow-lg backdrop-blur transition hover:border-aegis-cyan/50 hover:text-white"
            >
                <Bug className="h-3.5 w-3.5 text-aegis-cyan" />
                <span>Reportar</span>
            </button>

            {open && (
                <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm">
                    <div className="w-full max-w-md rounded-2xl border border-white/10 bg-zinc-950 p-5 text-white shadow-2xl">
                        <div className="mb-4 flex items-center justify-between">
                            <div className="flex items-center gap-2">
                                <Bug className="h-4 w-4 text-aegis-cyan" />
                                <h2 className="text-sm font-semibold">Reportar problema</h2>
                            </div>
                            <button
                                type="button"
                                onClick={resetAndClose}
                                className="rounded-lg p-1 text-zinc-400 transition hover:bg-white/10 hover:text-white"
                                aria-label="Cerrar"
                            >
                                <X className="h-4 w-4" />
                            </button>
                        </div>

                        {sentResult ? (
                            <div className="space-y-4">
                                <div className="flex items-start gap-2.5 rounded-xl border border-emerald-500/30 bg-emerald-500/10 p-3 text-xs text-emerald-200">
                                    <CheckCircle2 className="mt-0.5 h-4 w-4 shrink-0 text-emerald-400" />
                                    <div>
                                        <p className="font-medium">Reporte enviado correctamente</p>
                                        <p className="mt-1 text-emerald-200/80">
                                            ID: <code className="font-mono">{sentResult.report_id}</code>
                                            {sentResult.forwarded ? ' · Reenviado al servidor central.' : ' · Guardado en el servidor.'}
                                        </p>
                                        {sentResult.issue_url && (
                                            <a
                                                href={sentResult.issue_url}
                                                target="_blank"
                                                rel="noopener noreferrer"
                                                className="mt-2 inline-block font-medium text-aegis-cyan underline hover:text-white"
                                            >
                                                Ver Issue en GitHub →
                                            </a>
                                        )}
                                    </div>
                                </div>
                                <div className="flex justify-end gap-2">
                                    <button
                                        type="button"
                                        onClick={handleDownload}
                                        className="flex items-center gap-1.5 rounded-lg border border-white/15 px-3 py-1.5 text-xs text-zinc-200 transition hover:bg-white/10"
                                    >
                                        <Download className="h-3.5 w-3.5" />
                                        Descargar .json
                                    </button>
                                    <button
                                        type="button"
                                        onClick={resetAndClose}
                                        className="rounded-lg bg-aegis-cyan px-3.5 py-1.5 text-xs font-semibold text-black transition hover:opacity-90"
                                    >
                                        Listo
                                    </button>
                                </div>
                            </div>
                        ) : (
                            <div className="space-y-4">
                                <div>
                                    <p className="mb-2 text-xs text-zinc-400">¿Qué falló?</p>
                                    <div className="grid grid-cols-2 gap-2">
                                        {CATEGORIES.map((cat) => (
                                            <button
                                                key={cat.id}
                                                type="button"
                                                onClick={() => setCategory(cat.id)}
                                                className={`rounded-lg border px-2.5 py-1.5 text-left text-xs transition ${
                                                    category === cat.id
                                                        ? 'border-aegis-cyan bg-aegis-cyan/15 text-white'
                                                        : 'border-white/10 bg-white/5 text-zinc-300 hover:border-white/25'
                                                }`}
                                            >
                                                {cat.label}
                                            </button>
                                        ))}
                                    </div>
                                </div>

                                <div>
                                    <label htmlFor="bug-desc" className="mb-1.5 block text-xs text-zinc-400">
                                        Contanos en 1 línea qué estabas haciendo
                                    </label>
                                    <textarea
                                        id="bug-desc"
                                        value={description}
                                        onChange={(e) => setDescription(e.target.value)}
                                        rows={3}
                                        maxLength={2000}
                                        placeholder="Contanos brevemente qué estabas haciendo y qué pasó..."
                                        className="w-full resize-none rounded-lg border border-white/10 bg-black/50 p-2.5 text-xs text-white placeholder-zinc-500 outline-none focus:border-aegis-cyan/60"
                                    />
                                </div>

                                <label className="flex cursor-pointer items-center gap-2 text-xs text-zinc-300">
                                    <input
                                        type="checkbox"
                                        checked={includeLogs}
                                        onChange={(e) => setIncludeLogs(e.target.checked)}
                                        className="h-3.5 w-3.5 rounded border-white/20 bg-black accent-cyan-400"
                                    />
                                    <span>
                                        Incluir logs técnicos sanitizados (sin contraseñas, API keys ni chats)
                                    </span>
                                </label>

                                {errorMsg && (
                                    <p className="rounded-lg border border-red-500/30 bg-red-500/10 px-2.5 py-1.5 text-xs text-red-200">
                                        {errorMsg}
                                    </p>
                                )}

                                <div className="flex items-center justify-end gap-2 pt-1">
                                    <button
                                        type="button"
                                        onClick={handleDownload}
                                        className="flex items-center gap-1.5 rounded-lg border border-white/15 px-3 py-1.5 text-xs text-zinc-200 transition hover:bg-white/10"
                                    >
                                        <Download className="h-3.5 w-3.5" />
                                        Descargar .json
                                    </button>
                                    <button
                                        type="button"
                                        onClick={() => void handleSend()}
                                        disabled={submitting}
                                        className="flex items-center gap-1.5 rounded-lg bg-aegis-cyan px-3.5 py-1.5 text-xs font-semibold text-black transition hover:opacity-90 disabled:opacity-50"
                                    >
                                        <Send className="h-3.5 w-3.5" />
                                        {submitting ? 'Enviando...' : 'Enviar reporte'}
                                    </button>
                                </div>
                            </div>
                        )}
                    </div>
                </div>
            )}
        </>
    );
};
