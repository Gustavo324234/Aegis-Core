import React from 'react';
import { Settings, LogOut, LayoutDashboard, Eraser, Globe, Download } from 'lucide-react';
import { useAegisStore } from '../../store/useAegisStore';
import { useTranslation } from '../../i18n';
import { AssistantAvatar } from '../AssistantAvatar';
import { AgentBadge } from '../AgentBadge';
import { cn } from './chatUtils';

const StatusBadge: React.FC<{ status: string }> = ({ status }) => {
    const { t } = useTranslation();
    const lastError = useAegisStore((s) => s.lastError);
    const config: Record<string, { color: string, label: string }> = {
        idle: { color: 'bg-green-500', label: t('ws_status_idle') },
        thinking: { color: 'bg-aegis-purple animate-pulse shadow-[0_0_8px_rgba(191,0,255,0.6)]', label: t('ws_status_thinking') },
        executing_syscall: { color: 'bg-aegis-cyan animate-pulse', label: t('ws_status_syscall') },
        disconnected: { color: 'bg-red-500', label: t('ws_status_disconnected') },
        connecting: { color: 'bg-yellow-500 animate-bounce', label: t('ws_status_connecting') },
        error: { color: 'bg-red-600 shadow-[0_0_10px_rgba(255,0,0,0.5)]', label: lastError || t('ws_status_error') },
        listening: { color: 'bg-blue-500 animate-pulse shadow-[0_0_10px_rgba(59,130,246,0.8)]', label: t('ws_status_listening') },
        transcribing: { color: 'bg-pink-500 animate-pulse shadow-[0_0_10px_rgba(236,72,153,0.8)]', label: t('ws_status_transcribing') },
    };
    const current = config[status] || config.disconnected;
    return (
        <div className="flex items-center gap-2 group cursor-help" title={lastError || undefined}>
            <div className={cn("w-2 h-2 rounded-full", current.color)} />
            <span className={cn("text-[9px] font-bold font-mono uppercase tracking-tighter transition-all group-hover:text-white", status === 'error' ? "text-red-400" : "text-white/50")}>
                {current.label}
            </span>
        </div>
    );
};


interface ChatHeaderProps {
    agentName?: string | null;
    avatarId?: string;
    customAvatarUrl?: string;
    status: string;
    hasMessages: boolean;
    browserPanelOpen: boolean;
    onToggleBrowserPanel: () => void;
    onOpenSettings: () => void;
    onOpenDashboard: () => void;
    onClearChatView: () => Promise<void>;
    onExportMarkdown?: () => void;
    onLogout: () => void;
}

export const ChatHeader: React.FC<ChatHeaderProps> = ({
    agentName,
    avatarId,
    customAvatarUrl,
    status,
    hasMessages,
    browserPanelOpen,
    onToggleBrowserPanel,
    onOpenSettings,
    onOpenDashboard,
    onClearChatView,
    onExportMarkdown,
    onLogout,
}) => {
    const { t, lang } = useTranslation();

    return (
                <header className="shrink-0 border-b border-white/5 flex items-center justify-between px-4 sm:px-6 bg-black/50 backdrop-blur-2xl z-50" style={{ height: '52px' }}>
                    <div className="flex items-center gap-3">
                        <button
                            onClick={() => onOpenSettings()}
                            className="group flex items-center gap-2.5 px-2.5 py-1 rounded-full bg-white/[0.04] hover:bg-white/[0.08] border border-white/10 transition-all"
                            title={t('customize_assistant_hint')}
                        >
                            <AssistantAvatar
                                avatarId={avatarId}
                                customAvatarUrl={customAvatarUrl}
                                size="xs"
                            />
                            <span className="text-xs font-medium tracking-wide text-white/90 group-hover:text-aegis-cyan transition-colors">
                                {agentName || 'Aegis'}
                            </span>
                        </button>
                        <StatusBadge status={status} />
                    </div>

                    <div className="flex items-center gap-2">
                        <AgentBadge />
                        {hasMessages && onExportMarkdown && (
                            <button
                                onClick={onExportMarkdown}
                                className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg bg-white/[0.04] border border-white/10 text-[11px] font-mono text-white/65 hover:text-aegis-cyan hover:border-aegis-cyan/30 transition-all"
                                title={lang === 'en' ? 'Export chat as Markdown' : 'Exportar chat a Markdown'}
                            >
                                <Download className="w-3.5 h-3.5" />
                                <span className="hidden lg:inline">.md</span>
                            </button>
                        )}
                        {hasMessages && (
                            <button
                                onClick={() => { void onClearChatView(); }}
                                className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg bg-white/[0.04] border border-white/10 text-[11px] font-mono text-white/65 hover:text-aegis-cyan hover:border-aegis-cyan/30 transition-all"
                                title={t('clear_view_hint')}
                            >
                                <Eraser className="w-3.5 h-3.5" />
                                <span className="hidden md:inline">{t('clear_view')}</span>
                            </button>
                        )}
                        <button
                            onClick={() => onToggleBrowserPanel()}
                            className={`flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg border text-xs font-medium transition-all ${
                                browserPanelOpen
                                    ? 'bg-aegis-cyan/20 border-aegis-cyan/45 text-aegis-cyan'
                                    : 'bg-white/[0.04] hover:bg-aegis-cyan/15 border-white/10 hover:border-aegis-cyan/35 text-white/75 hover:text-aegis-cyan'
                            }`}
                            title={t('browser_title')}
                        >
                            <Globe className="w-3.5 h-3.5" />
                            <span className="hidden md:inline">{t('browser_title')}</span>
                        </button>
                        <button
                            onClick={() => onOpenDashboard()}
                            className="flex items-center gap-2 px-3 py-1.5 rounded-lg bg-white/[0.05] hover:bg-aegis-cyan/15 border border-white/10 hover:border-aegis-cyan/35 text-xs font-medium text-white/85 hover:text-aegis-cyan transition-all"
                            title={t('my_space_hint')}
                        >
                            <LayoutDashboard className="w-3.5 h-3.5 text-aegis-cyan" />
                            <span>{t('my_space')}</span>
                        </button>
                        <button
                            onClick={() => onOpenSettings()}
                            className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg bg-white/[0.04] hover:bg-white/[0.09] border border-white/10 text-xs text-white/70 hover:text-white transition-all"
                            title={t('settings_panel')}
                        >
                            <Settings className="w-3.5 h-3.5" />
                            <span className="hidden sm:inline">{t('nav_settings')}</span>
                        </button>
                        <button
                            onClick={onLogout}
                            className="p-2 rounded-lg hover:bg-white/5 text-white/35 hover:text-red-400 transition-colors"
                            title={t('disconnect')}
                        >
                            <LogOut className="w-3.5 h-3.5" />
                        </button>
                    </div>
                </header>
    );
};
