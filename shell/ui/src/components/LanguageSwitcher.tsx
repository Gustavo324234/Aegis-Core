import React from 'react';
import { Globe } from 'lucide-react';
import { useTranslation } from '../i18n';

interface LanguageSwitcherProps {
    className?: string;
}

export const LanguageSwitcher: React.FC<LanguageSwitcherProps> = ({ className = '' }) => {
    const { lang, setLanguage } = useTranslation();

    return (
        <div
            className={`inline-flex items-center gap-1 bg-white/5 border border-white/10 rounded-full px-2 py-1 text-[10px] font-mono backdrop-blur-md ${className}`}
            role="group"
            aria-label="Language selector"
        >
            <Globe className="w-3 h-3 text-aegis-cyan/80 mr-0.5" />
            <button
                type="button"
                onClick={() => setLanguage('es')}
                className={`px-1.5 py-0.5 rounded-full transition-colors ${
                    lang === 'es'
                        ? 'bg-aegis-cyan text-black font-bold'
                        : 'text-white/60 hover:text-white'
                }`}
            >
                ES
            </button>
            <button
                type="button"
                onClick={() => setLanguage('en')}
                className={`px-1.5 py-0.5 rounded-full transition-colors ${
                    lang === 'en'
                        ? 'bg-aegis-cyan text-black font-bold'
                        : 'text-white/60 hover:text-white'
                }`}
            >
                EN
            </button>
        </div>
    );
};

export default LanguageSwitcher;
