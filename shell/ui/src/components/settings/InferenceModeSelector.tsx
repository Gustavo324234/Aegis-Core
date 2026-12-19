import React, { useEffect, useState } from 'react';

export type InferenceMode = 'LocalOnly' | 'Hybrid' | 'CloudOnly';

const STORAGE_KEY = 'aegis_inference_mode';

export const InferenceModeSelector: React.FC = () => {
    const [mode, setMode] = useState<InferenceMode>('Hybrid');

    useEffect(() => {
        const stored = window.localStorage.getItem(STORAGE_KEY);
        if (stored === 'LocalOnly' || stored === 'Hybrid' || stored === 'CloudOnly') {
            setMode(stored);
        }
    }, []);

    const choose = (next: InferenceMode) => {
        setMode(next);
        window.localStorage.setItem(STORAGE_KEY, next);
    };

    const modes: InferenceMode[] = ['LocalOnly', 'Hybrid', 'CloudOnly'];

    return (
        <div className="space-y-3">
            <div className="text-[10px] font-mono text-white/40 uppercase tracking-widest">
                Modo de inferencia
            </div>
            <div className="flex gap-2" role="group" aria-label="Modo de inferencia">
                {modes.map((item) => (
                    <button
                        key={item}
                        type="button"
                        onClick={() => choose(item)}
                        aria-pressed={mode === item}
                        title={item}
                        className={`px-3 py-2 rounded-lg border text-xs font-mono uppercase tracking-wider transition-all focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-aegis-cyan ${
                            mode === item
                                ? 'bg-aegis-cyan/20 text-aegis-cyan border-aegis-cyan/30'
                                : 'text-white/40 hover:text-white hover:bg-white/5 border-white/10'
                        }`}
                    >
                        {item}
                    </button>
                ))}
            </div>
            <p className="text-[9px] font-mono text-white/30 uppercase tracking-widest">
                Modo actual: {mode}. Si el runtime local no esta disponible, el sistema degrada con mensaje claro.
            </p>
        </div>
    );
};
