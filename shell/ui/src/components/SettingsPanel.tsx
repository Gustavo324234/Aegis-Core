import React, { useState, useCallback, useEffect, Suspense, lazy } from 'react';
import { motion, AnimatePresence } from 'framer-motion';
import { Settings, X, Cpu, Globe, Sparkles, Terminal, QrCode, Brain } from 'lucide-react';
import { useTranslation } from '../i18n';
import { useAegisStore } from '../store/useAegisStore';
import { AssistantProfileTab } from './settings/AssistantProfileTab';
import { MotorAiTab } from './settings/MotorAiTab';
import { AccountTab } from './settings/AccountTab';
import { SystemTab } from './settings/SystemTab';
import { MemoryTab } from './settings/MemoryTab';

const ConnectionQR = lazy(() =>
    import('./ConnectionQR').then((m) => ({ default: m.ConnectionQR })),
);

interface SettingsPanelProps {
    onClose: () => void;
    tenantId: string;
    sessionKey: string;
}

type TabId = 'perfil' | 'motor' | 'memoria' | 'cuenta' | 'sistema';

const TABS = (
    t: (key: string) => string,
    isEn: boolean,
): { id: TabId; label: string; icon: React.ReactNode }[] => [
    { id: 'perfil', label: t('tab_assistant'), icon: <Sparkles className="w-4 h-4" /> },
    { id: 'motor', label: t('tab_motor'), icon: <Cpu className="w-4 h-4" /> },
    { id: 'memoria', label: isEn ? 'Memory' : 'Memoria', icon: <Brain className="w-4 h-4" /> },
    { id: 'cuenta', label: t('tab_account'), icon: <Globe className="w-4 h-4" /> },
    { id: 'sistema', label: t('tab_system'), icon: <Terminal className="w-4 h-4" /> },
];


const SettingsPanel: React.FC<SettingsPanelProps> = ({ onClose, tenantId, sessionKey }) => {
    const { t, lang } = useTranslation();
    const isOwner = useAegisStore((s) => s.isOwner);
    const [activeTab, setActiveTab] = useState<TabId>('perfil');
    const [openConnect, setOpenConnect] = useState(false);
    const [showQR, setShowQR] = useState(false);
    const [availableUpdateTag, setAvailableUpdateTag] = useState<string | null>(null);
    const openOrionPanel = useCallback(() => {
        setOpenConnect(true);
        setActiveTab('motor');
    }, []);
    useEffect(() => {
        if (!isOwner || !tenantId || !sessionKey) return;
        let active = true;
        fetch('/api/system/update-status', {
            headers: {
                'x-citadel-tenant': tenantId,
                'x-citadel-key': sessionKey,
            },
        })
            .then((r) => (r.ok ? r.json() : null))
            .then((d: { update_available?: boolean; latest_tag?: string | null } | null) => {
                if (active && d?.update_available && d.latest_tag) {
                    setAvailableUpdateTag(d.latest_tag);
                }
            })
            .catch(() => {});
        return () => {
            active = false;
        };
    }, [isOwner, tenantId, sessionKey]);
    const tabs = TABS(t, lang === 'en');

    return (
        <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            className="fixed inset-0 z-[100] flex items-center justify-center p-4 bg-black/80 backdrop-blur-md"
        >
            <motion.div
                initial={{ scale: 0.95, opacity: 0 }}
                animate={{ scale: 1, opacity: 1 }}
                exit={{ scale: 0.95, opacity: 0 }}
                className="w-full max-w-2xl bg-aegis-steel border border-white/10 rounded-2xl overflow-hidden shadow-2xl max-h-[90vh] flex flex-col"
            >
                <div className="p-6 border-b border-white/5 flex justify-between items-center bg-black/40 shrink-0">
                    <div className="flex items-center gap-3">
                        <Settings className="w-5 h-5 text-aegis-cyan" />
                        <h3 className="text-sm font-mono font-bold tracking-widest text-aegis-cyan uppercase">
                            {t('settings_panel')}
                        </h3>
                        {isOwner && availableUpdateTag && (
                            <span
                                className="px-2 py-0.5 rounded-full bg-amber-500/15 border border-amber-400/35 text-[10px] font-mono text-amber-200"
                                title="Run: sudo aegis update"
                            >
                                {availableUpdateTag} disponible · sudo aegis update
                            </span>
                        )}
                    </div>
                    <div className="flex items-center gap-2">
                        <button
                            type="button"
                            onClick={() => setShowQR(true)}
                            title="Vincular la app Android o descargar el APK"
                            className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg bg-white/5 hover:bg-white/10 border border-white/10 text-[10px] font-mono uppercase tracking-wider text-white/60 hover:text-white transition-colors"
                        >
                            <QrCode className="w-3.5 h-3.5 text-emerald-400" />
                            App Android
                        </button>
                        <button
                            onClick={onClose}
                            className="text-white/20 hover:text-white transition-colors p-1"
                        >
                            <X className="w-5 h-5" />
                        </button>
                    </div>
                </div>

                <div className="flex gap-1 p-2 border-b border-white/5 bg-black/20 shrink-0 overflow-x-auto">
                    {tabs.map((tab) => (
                        <button
                            key={tab.id}
                            onClick={() => setActiveTab(tab.id)}
                            className={`flex items-center gap-2 px-4 py-2.5 rounded-lg transition-all text-xs font-mono uppercase tracking-widest whitespace-nowrap ${
                                activeTab === tab.id
                                    ? 'bg-aegis-cyan/20 text-aegis-cyan border border-aegis-cyan/30'
                                    : 'text-white/40 hover:text-white hover:bg-white/5 border border-transparent'
                            }`}
                        >
                            {tab.icon}
                            {tab.label}
                        </button>
                    ))}
                </div>

                <div className="p-6 overflow-y-auto flex-1">
                    <AnimatePresence mode="wait">
                        <motion.div
                            key={activeTab}
                            initial={{ opacity: 0, y: 10 }}
                            animate={{ opacity: 1, y: 0 }}
                            exit={{ opacity: 0, y: -10 }}
                            transition={{ duration: 0.15 }}
                            className="h-full"
                        >
                            {activeTab === 'perfil' && <AssistantProfileTab tenantId={tenantId} sessionKey={sessionKey} />}
                            {activeTab === 'motor' && <MotorAiTab tenantId={tenantId} sessionKey={sessionKey} openConnect={openConnect} />}
                            {activeTab === 'memoria' && <MemoryTab tenantId={tenantId} sessionKey={sessionKey} />}
                            {activeTab === 'cuenta' && <AccountTab tenantId={tenantId} sessionKey={sessionKey} onClose={onClose} onOpenOrion={openOrionPanel} onOpenQR={() => setShowQR(true)} />}
                            {activeTab === 'sistema' && <SystemTab tenantId={tenantId} sessionKey={sessionKey} />}
                        </motion.div>
                    </AnimatePresence>
                </div>
            </motion.div>
            {showQR && (
                <Suspense fallback={null}>
                    <ConnectionQR onClose={() => setShowQR(false)} />
                </Suspense>
            )}
        </motion.div>
    );
};

export default SettingsPanel;
