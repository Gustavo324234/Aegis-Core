import React, { useCallback, useEffect, useState } from 'react';
import { Brain, Loader2, RefreshCw, Search, Trash2 } from 'lucide-react';
import { useTranslation } from '../../i18n';

interface PersonalFactItem {
    id: number;
    category: string;
    fact: string;
    source: string;
    created_at: string;
}

interface MemoryTabProps {
    tenantId: string;
    sessionKey: string;
}

export const MemoryTab: React.FC<MemoryTabProps> = ({ tenantId, sessionKey }) => {
    const { lang } = useTranslation();
    const isEn = lang === 'en';
    const [facts, setFacts] = useState<PersonalFactItem[]>([]);
    const [query, setQuery] = useState('');
    const [loading, setLoading] = useState(false);
    const [deletingId, setDeletingId] = useState<number | null>(null);

    const loadFacts = useCallback(
        async (search: string) => {
            setLoading(true);
            try {
                const params = new URLSearchParams({ limit: '100' });
                if (search.trim()) params.set('q', search.trim());
                const res = await fetch(`/api/personal/facts?${params.toString()}`, {
                    headers: {
                        'x-citadel-tenant': tenantId,
                        'x-citadel-key': sessionKey,
                    },
                });
                if (!res.ok) return;
                const data = (await res.json()) as { facts?: PersonalFactItem[] };
                setFacts(Array.isArray(data.facts) ? data.facts : []);
            } catch {
                // Keep existing list on transient errors.
            } finally {
                setLoading(false);
            }
        },
        [tenantId, sessionKey],
    );

    useEffect(() => {
        void loadFacts('');
    }, [loadFacts]);

    const handleDelete = async (id: number) => {
        setDeletingId(id);
        try {
            const res = await fetch(`/api/personal/facts/${id}`, {
                method: 'DELETE',
                headers: {
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
            });
            if (res.ok) {
                setFacts((prev) => prev.filter((f) => f.id !== id));
            }
        } finally {
            setDeletingId(null);
        }
    };

    return (
        <div className="space-y-4">
            <div className="flex items-start justify-between gap-3">
                <div>
                    <h4 className="text-xs font-mono uppercase tracking-widest text-aegis-cyan flex items-center gap-2">
                        <Brain className="w-4 h-4" />
                        {isEn ? 'Transparent Memory (SQLCipher)' : 'Memoria Transparente (SQLCipher)'}
                    </h4>
                    <p className="text-[11px] text-white/50 mt-1">
                        {isEn
                            ? 'Inspect everything Aegis remembers in your encrypted enclave and forget any entry in one click.'
                            : 'Revisá todo lo que Aegis recuerda en tu enclave cifrado y borrá cualquier dato en un clic.'}
                    </p>
                </div>
                <button
                    type="button"
                    onClick={() => void loadFacts(query)}
                    disabled={loading}
                    className="p-2 rounded-lg border border-white/10 text-white/60 hover:text-white hover:border-white/30 transition disabled:opacity-40"
                    title={isEn ? 'Refresh memory' : 'Actualizar memoria'}
                >
                    <RefreshCw className={`w-3.5 h-3.5 ${loading ? 'animate-spin' : ''}`} />
                </button>
            </div>

            <form
                onSubmit={(e) => {
                    e.preventDefault();
                    void loadFacts(query);
                }}
                className="flex items-center gap-2"
            >
                <div className="relative flex-1">
                    <Search className="w-3.5 h-3.5 text-white/35 absolute left-3 top-1/2 -translate-y-1/2" />
                    <input
                        type="text"
                        value={query}
                        onChange={(e) => setQuery(e.target.value)}
                        placeholder={isEn ? 'Filter memories...' : 'Buscar recuerdos...'}
                        className="w-full pl-9 pr-3 py-2 rounded-lg bg-black/30 border border-white/10 text-xs font-mono text-white placeholder-white/30 focus:outline-none focus:border-aegis-cyan"
                    />
                </div>
                <button
                    type="submit"
                    className="px-3 py-2 rounded-lg border border-aegis-cyan/40 bg-aegis-cyan/10 text-aegis-cyan text-xs font-mono hover:bg-aegis-cyan/20 transition"
                >
                    {isEn ? 'Search' : 'Buscar'}
                </button>
            </form>

            {loading && facts.length === 0 ? (
                <div className="py-8 flex items-center justify-center gap-2 text-xs font-mono text-white/40">
                    <Loader2 className="w-4 h-4 animate-spin" />
                    {isEn ? 'Loading encrypted memory...' : 'Cargando memoria cifrada...'}
                </div>
            ) : facts.length === 0 ? (
                <div className="py-8 text-center text-xs font-mono text-white/35 border border-dashed border-white/10 rounded-xl">
                    {isEn
                        ? 'No saved facts match this filter yet.'
                        : 'Todavía no hay recuerdos guardados que coincidan.'}
                </div>
            ) : (
                <div className="space-y-2 max-h-[380px] overflow-y-auto pr-1">
                    {facts.map((item) => (
                        <div
                            key={item.id}
                            className="flex items-start justify-between gap-3 p-3 rounded-xl bg-black/30 border border-white/10"
                        >
                            <div className="min-w-0 flex-1 space-y-1">
                                <div className="flex items-center gap-2 text-[10px] font-mono">
                                    <span className="px-1.5 py-0.5 rounded bg-aegis-cyan/10 border border-aegis-cyan/30 text-aegis-cyan uppercase">
                                        {item.category}
                                    </span>
                                    <span className="text-white/30">#{item.id}</span>
                                </div>
                                <p className="text-xs text-white/85 leading-relaxed break-words">
                                    {item.fact}
                                </p>
                            </div>
                            <button
                                type="button"
                                onClick={() => void handleDelete(item.id)}
                                disabled={deletingId === item.id}
                                className="p-1.5 rounded-lg text-white/35 hover:text-rose-400 hover:bg-rose-500/10 transition shrink-0 disabled:opacity-40"
                                title={isEn ? 'Forget this memory' : 'Olvidar este recuerdo'}
                                aria-label={isEn ? 'Forget this memory' : 'Olvidar este recuerdo'}
                            >
                                {deletingId === item.id ? (
                                    <Loader2 className="w-3.5 h-3.5 animate-spin" />
                                ) : (
                                    <Trash2 className="w-3.5 h-3.5" />
                                )}
                            </button>
                        </div>
                    ))}
                </div>
            )}
        </div>
    );
};
