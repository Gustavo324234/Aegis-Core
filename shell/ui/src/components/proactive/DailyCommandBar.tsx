import React, { useCallback, useEffect, useState } from 'react';
import { isSafeHttpUrl } from '../../utils/safeUrl';
import {
    Calendar,
    Code2,
    ExternalLink,
    MessageCircle,
    Music2,
    Sparkles,
    Sun,
    GitBranch,
} from 'lucide-react';
import { useShallow } from 'zustand/react/shallow';
import { useAegisStore } from '../../store/useAegisStore';

interface DailyCalendarEvent {
    id: string;
    title: string;
    start: string;
    html_link?: string;
}

interface DailyBriefing {
    summary?: string;
    pr_url?: string | null;
    created_at?: string;
}

interface DailyHubResponse {
    connections?: {
        google?: { connected?: boolean };
        spotify?: { connected?: boolean };
        whatsapp?: { connected?: boolean };
        autodev?: {
            configured?: boolean;
            repo?: string | null;
            enabled?: boolean;
            continuous_24_7?: boolean;
            verification_branch?: string;
            compare_url?: string | null;
        };
    };
    today?: {
        calendar_events?: DailyCalendarEvent[];
        overdue_reminders_count?: number;
        due_today_count?: number;
        autodev_briefings?: DailyBriefing[];
    };
}

export interface DailyCommandBarProps {
    onOpenCalendar: () => void;
    onOpenDevStudio: () => void;
    onOpenSettings: () => void;
}

function formatEventTime(raw: string): string {
    if (!raw) return '--:--';
    if (raw.length === 10) return 'Todo el día';
    const d = new Date(raw);
    if (Number.isNaN(d.getTime())) return raw.slice(11, 16) || raw;
    return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
}

export const DailyCommandBar: React.FC<DailyCommandBarProps> = ({
    onOpenCalendar,
    onOpenDevStudio,
    onOpenSettings,
}) => {
    const { tenantId, sessionKey, setCurrentView, sendMessage } = useAegisStore(
        useShallow((s) => ({
            tenantId: s.tenantId,
            sessionKey: s.sessionKey,
            setCurrentView: s.setCurrentView,
            sendMessage: s.sendMessage,
        })),
    );
    const [hub, setHub] = useState<DailyHubResponse | null>(null);

    const loadHub = useCallback(async () => {
        if (!tenantId || !sessionKey) return;
        try {
            const res = await fetch('/api/personal/daily-hub', {
                headers: {
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
            });
            if (!res.ok) return;
            const data = (await res.json()) as DailyHubResponse;
            if (data && typeof data === 'object' && data.connections) {
                setHub(data);
            }
        } catch {
            // Silent fallback when endpoint is unavailable in isolated tests
        }
    }, [tenantId, sessionKey]);

    useEffect(() => {
        void loadHub();
    }, [loadHub]);

    if (!tenantId || !sessionKey) return null;

    const googleOk = Boolean(hub?.connections?.google?.connected);
    const spotifyOk = Boolean(hub?.connections?.spotify?.connected);
    const whatsappOk = Boolean(hub?.connections?.whatsapp?.connected);
    const autodev = hub?.connections?.autodev;
    const verificationBranch = autodev?.verification_branch || 'aegis/autodev';
    const calendarEvents = hub?.today?.calendar_events ?? [];
    const overdueCount = hub?.today?.overdue_reminders_count ?? 0;
    const dueTodayCount = hub?.today?.due_today_count ?? 0;
    const compareUrl = autodev?.compare_url ?? null;

    const handlePlanDay = () => {
        setCurrentView('chat');
        sendMessage(
            'Armame mi resumen ejecutivo de hoy cruzando mi calendario, recordatorios pendientes/vencidos y avances de Aegis Dev, con las 3 prioridades del día.',
        );
    };

    return (
        <section
            data-testid="daily-command-bar"
            className="glass rounded-2xl border border-white/10 p-4 space-y-3"
        >
            <div className="flex flex-wrap items-center justify-between gap-3">
                <div className="flex flex-wrap items-center gap-2">
                    <button
                        type="button"
                        onClick={onOpenSettings}
                        className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-white/[0.04] hover:bg-white/[0.08] border border-white/10 text-[10px] font-mono text-white/80 transition-colors"
                        title="Configurar Google Calendar & Gmail"
                    >
                        <span
                            className={`w-1.5 h-1.5 rounded-full ${googleOk ? 'bg-emerald-400' : 'bg-white/30'}`}
                        />
                        <Calendar className="w-3 h-3 text-aegis-cyan" />
                        <span>Google Calendar &amp; Gmail</span>
                    </button>

                    <button
                        type="button"
                        onClick={onOpenSettings}
                        className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-white/[0.04] hover:bg-white/[0.08] border border-white/10 text-[10px] font-mono text-white/80 transition-colors"
                        title="Configurar WhatsApp"
                    >
                        <span
                            className={`w-1.5 h-1.5 rounded-full ${whatsappOk ? 'bg-emerald-400' : 'bg-white/30'}`}
                        />
                        <MessageCircle className="w-3 h-3 text-emerald-400" />
                        <span>WhatsApp</span>
                    </button>

                    <button
                        type="button"
                        onClick={onOpenSettings}
                        className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-white/[0.04] hover:bg-white/[0.08] border border-white/10 text-[10px] font-mono text-white/80 transition-colors"
                        title="Configurar Spotify"
                    >
                        <span
                            className={`w-1.5 h-1.5 rounded-full ${spotifyOk ? 'bg-emerald-400' : 'bg-white/30'}`}
                        />
                        <Music2 className="w-3 h-3 text-green-400" />
                        <span>Spotify</span>
                    </button>

                    <button
                        type="button"
                        onClick={onOpenDevStudio}
                        className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-purple-500/10 hover:bg-purple-500/20 border border-purple-400/30 text-[10px] font-mono text-purple-200 transition-colors"
                        title="Abrir Aegis Dev Studio & AutoDev 24/7"
                    >
                        <span
                            className={`w-1.5 h-1.5 rounded-full ${autodev?.enabled ? 'bg-purple-400 animate-pulse' : 'bg-white/30'}`}
                        />
                        <GitBranch className="w-3 h-3 text-purple-300" />
                        <span>
                            {autodev?.continuous_24_7 ? '24/7' : 'Nocturno'} · {verificationBranch}
                        </span>
                    </button>
                </div>

                <div className="flex flex-wrap items-center gap-2">
                    <button
                        type="button"
                        onClick={handlePlanDay}
                        className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-aegis-cyan text-black font-mono text-[11px] font-semibold hover:opacity-90 transition-opacity"
                    >
                        <Sun className="w-3.5 h-3.5" />
                        Planificar mi día
                    </button>
                    <button
                        type="button"
                        onClick={onOpenCalendar}
                        className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-white/[0.06] hover:bg-white/[0.1] border border-white/10 font-mono text-[11px] text-white/85 transition-colors"
                    >
                        <Calendar className="w-3.5 h-3.5 text-aegis-cyan" />
                        Calendario
                        {(overdueCount > 0 || dueTodayCount > 0) && (
                            <span className="px-1.5 py-0.5 rounded-full bg-aegis-cyan/20 text-aegis-cyan text-[9px]">
                                {overdueCount > 0 ? `${overdueCount}!` : dueTodayCount}
                            </span>
                        )}
                    </button>
                    <button
                        type="button"
                        onClick={onOpenDevStudio}
                        className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-white/[0.06] hover:bg-white/[0.1] border border-white/10 font-mono text-[11px] text-white/85 transition-colors"
                    >
                        <Code2 className="w-3.5 h-3.5 text-purple-300" />
                        Dev &amp; 24/7
                    </button>
                </div>
            </div>

            {(calendarEvents.length > 0 || compareUrl) && (
                <div className="flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-white/10 text-[11px]">
                    <div className="flex flex-wrap items-center gap-2 min-w-0">
                        {calendarEvents.length > 0 && (
                            <span className="inline-flex items-center gap-1 text-[10px] font-mono uppercase text-white/45">
                                <Sparkles className="w-3 h-3 text-aegis-cyan" /> Hoy:
                            </span>
                        )}
                        {calendarEvents.slice(0, 3).map((ev) => (
                            <span
                                key={ev.id || `${ev.start}-${ev.title}`}
                                className="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-lg bg-white/[0.04] border border-white/10 font-mono text-[10px] text-white/80 max-w-[240px] truncate"
                            >
                                <span className="text-aegis-cyan shrink-0">{formatEventTime(ev.start)}</span>
                                <span className="truncate">{ev.title}</span>
                            </span>
                        ))}
                    </div>

                    {isSafeHttpUrl(compareUrl) && (
                        <a
                            href={isSafeHttpUrl(compareUrl)!}
                            target="_blank"
                            rel="noopener noreferrer"
                            className="inline-flex items-center gap-1 text-[10px] font-mono text-purple-300 hover:text-purple-200 underline underline-offset-2 shrink-0"
                        >
                            Ver mejoras en rama {verificationBranch}
                            <ExternalLink className="w-3 h-3" />
                        </a>
                    )}
                </div>
            )}
        </section>
    );
};
