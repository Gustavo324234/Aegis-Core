import React, { useState } from 'react';
import { Check, Copy, Download, Eye, X } from 'lucide-react';
import { renderMermaidLiteToSvg } from '../../utils/mermaidLiteSvg';

interface CodePreviewDrawerProps {
    code: string;
    language: 'html' | 'svg' | 'mermaid';
    onClose: () => void;
}

const STRICT_CSP =
    "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data:;";

function buildSandboxedSrcDoc(code: string, language: 'html' | 'svg' | 'mermaid'): string {
    const body =
        language === 'mermaid'
            ? `<div style="display:flex;align-items:center;justify-content:center;min-height:100vh;padding:16px;background:#0b0f17;color:#fff;">${renderMermaidLiteToSvg(code)}</div>`
            : language === 'svg'
            ? `<div style="display:flex;align-items:center;justify-content:center;min-height:100vh;padding:16px;background:#0b0f17;color:#fff;">${code}</div>`
            : code;
    return `<!doctype html><html><head><meta charset="utf-8"/><meta http-equiv="Content-Security-Policy" content="${STRICT_CSP}"/></head><body style="margin:0;background:#ffffff;">${body}</body></html>`;
}

export const CodePreviewDrawer: React.FC<CodePreviewDrawerProps> = ({ code, language, onClose }) => {
    const [copied, setCopied] = useState(false);

    const handleCopy = async () => {
        try {
            await navigator.clipboard.writeText(code);
            setCopied(true);
            setTimeout(() => setCopied(false), 1500);
        } catch {
            // Ignore clipboard permission failures.
        }
    };

    const handleDownload = () => {
        const blob = new Blob([code], {
            type: language === 'svg' ? 'image/svg+xml' : 'text/html',
        });
        const url = URL.createObjectURL(blob);
        const a = document.createElement('a');
        a.href = url;
        a.download = `preview.${language}`;
        a.click();
        URL.revokeObjectURL(url);
    };

    return (
        <div
            className="fixed inset-0 z-[120] flex justify-end bg-black/60 backdrop-blur-sm"
            onClick={onClose}
        >
            <div
                className="flex h-full w-full max-w-2xl flex-col border-l border-white/15 bg-[#0b0f17] shadow-2xl"
                onClick={(e) => e.stopPropagation()}
            >
                <div className="flex items-center justify-between border-b border-white/10 px-4 py-3">
                    <div className="flex items-center gap-2 text-xs font-mono text-white/85">
                        <Eye className="h-4 w-4 text-aegis-cyan" />
                        <span>Sandboxed Preview · {language.toUpperCase()}</span>
                    </div>
                    <div className="flex items-center gap-1.5">
                        <button
                            type="button"
                            onClick={() => {
                                void handleCopy();
                            }}
                            className="inline-flex items-center gap-1 rounded-md border border-white/10 bg-white/5 px-2 py-1 text-[11px] font-mono text-white/75 hover:text-white"
                        >
                            {copied ? <Check className="h-3 w-3 text-emerald-400" /> : <Copy className="h-3 w-3" />}
                            {copied ? 'Copied' : 'Copy'}
                        </button>
                        <button
                            type="button"
                            onClick={handleDownload}
                            className="inline-flex items-center gap-1 rounded-md border border-white/10 bg-white/5 px-2 py-1 text-[11px] font-mono text-white/75 hover:text-white"
                        >
                            <Download className="h-3 w-3" />
                            Download
                        </button>
                        <button
                            type="button"
                            onClick={onClose}
                            className="rounded-md p-1.5 text-white/60 hover:bg-white/10 hover:text-white"
                            aria-label="Close preview"
                        >
                            <X className="h-4 w-4" />
                        </button>
                    </div>
                </div>
                <div className="flex-1 bg-white">
                    <iframe
                        title="Sandboxed code preview"
                        sandbox="allow-scripts"
                        srcDoc={buildSandboxedSrcDoc(code, language)}
                        className="h-full w-full border-0"
                    />
                </div>
            </div>
        </div>
    );
};
