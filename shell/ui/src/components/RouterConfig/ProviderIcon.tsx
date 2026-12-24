import React from 'react';
import {
    Cloud,
    Cpu,
    GitBranch,
    Server,
    Sparkles,
    Terminal,
    Waves,
    Zap,
} from 'lucide-react';

interface ProviderIconProps {
    provider: string;
    className?: string;
}

export const ProviderIcon: React.FC<ProviderIconProps> = ({ provider, className = 'w-4 h-4' }) => {
    switch (provider) {
        case 'openai':
            return (
                <svg
                    viewBox="0 0 24 24"
                    fill="none"
                    stroke="currentColor"
                    strokeWidth="1.8"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                    className={`${className} text-emerald-400`}
                    aria-hidden="true"
                >
                    <circle cx="12" cy="12" r="9" />
                    <path d="M12 7v10M7.7 9.5l8.6 5M16.3 9.5l-8.6 5" />
                </svg>
            );
        case 'anthropic':
            return (
                <svg
                    viewBox="0 0 24 24"
                    fill="none"
                    stroke="currentColor"
                    strokeWidth="2"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                    className={`${className} text-amber-400`}
                    aria-hidden="true"
                >
                    <path d="M4 19 9.5 5h1.8L16 19" />
                    <path d="M6.4 14h6.8" />
                    <path d="M14.5 5 20 19" />
                </svg>
            );
        case 'gemini':
            return <Sparkles className={`${className} text-sky-400`} aria-hidden="true" />;
        case 'groq':
            return <Zap className={`${className} text-orange-400`} aria-hidden="true" />;
        case 'openrouter':
            return (
                <svg
                    viewBox="0 0 24 24"
                    fill="none"
                    stroke="currentColor"
                    strokeWidth="1.9"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                    className={`${className} text-aegis-cyan`}
                    aria-hidden="true"
                >
                    <circle cx="5" cy="12" r="2.2" />
                    <circle cx="19" cy="6" r="2.2" />
                    <circle cx="19" cy="18" r="2.2" />
                    <path d="M7.2 12h4.2l5.4-5.2" />
                    <path d="M11.4 12l5.4 5.2" />
                </svg>
            );
        case 'cerebras':
            return <Cpu className={`${className} text-fuchsia-400`} aria-hidden="true" />;
        case 'sambanova':
            return <Waves className={`${className} text-rose-400`} aria-hidden="true" />;
        case 'github_models':
            return <GitBranch className={`${className} text-white/85`} aria-hidden="true" />;
        case 'mistral':
            return (
                <svg
                    viewBox="0 0 24 24"
                    fill="currentColor"
                    className={`${className} text-amber-500`}
                    aria-hidden="true"
                >
                    <rect x="3" y="4" width="4" height="4" rx="0.5" />
                    <rect x="17" y="4" width="4" height="4" rx="0.5" />
                    <rect x="3" y="9" width="4" height="4" rx="0.5" />
                    <rect x="7.5" y="9" width="4" height="4" rx="0.5" />
                    <rect x="12.5" y="9" width="4" height="4" rx="0.5" />
                    <rect x="17" y="9" width="4" height="4" rx="0.5" />
                    <rect x="3" y="14" width="4" height="6" rx="0.5" />
                    <rect x="10" y="14" width="4" height="4" rx="0.5" />
                    <rect x="17" y="14" width="4" height="6" rx="0.5" />
                </svg>
            );
        case 'deepseek':
            return (
                <svg
                    viewBox="0 0 24 24"
                    fill="none"
                    stroke="currentColor"
                    strokeWidth="1.9"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                    className={`${className} text-blue-400`}
                    aria-hidden="true"
                >
                    <path d="M3 13c2-4 6-7 11-7 4 0 7 2.5 7 6 0 4-3.5 7-8.5 7-4 0-7.5-2-9.5-6Z" />
                    <circle cx="14.5" cy="11" r="1" fill="currentColor" />
                    <path d="M7 13c1.5 1 3 1 4.5 0" />
                </svg>
            );
        case 'grok':
            return (
                <svg
                    viewBox="0 0 24 24"
                    fill="none"
                    stroke="currentColor"
                    strokeWidth="2.1"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                    className={`${className} text-zinc-200`}
                    aria-hidden="true"
                >
                    <path d="M5 19 19 5" />
                    <path d="M6 6l12 12" />
                </svg>
            );
        case 'ollama':
            return <Server className={`${className} text-emerald-400`} aria-hidden="true" />;
        case 'ollama_cloud':
            return <Cloud className={`${className} text-sky-400`} aria-hidden="true" />;
        default:
            return <Terminal className={`${className} text-indigo-400`} aria-hidden="true" />;
    }
};
