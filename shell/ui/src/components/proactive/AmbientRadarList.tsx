import React from 'react';
import { CalendarClock, Eye, ListTodo, UserCheck } from 'lucide-react';
import { useTranslation } from '../../i18n';
import type { RadarAmbientBriefings } from './radarTypes';

interface AmbientRadarListProps {
    data: RadarAmbientBriefings;
}

export const AmbientRadarList: React.FC<AmbientRadarListProps> = ({ data }) => {
    const { t } = useTranslation();
    const briefings = data.briefings ?? [];
    const openLoops = data.open_loops ?? [];
    const watching = data.watching ?? [];
    const isEmpty = briefings.length === 0 && openLoops.length === 0 && watching.length === 0;

    if (isEmpty) {
        return (
            <p className="text-[11px] text-white/65 text-center py-3">
                {t('radar_ambient_empty')}
            </p>
        );
    }

    return (
        <div className="space-y-2.5" data-testid="ambient-radar-list">
            {briefings.map((item) => (
                <div
                    key={`briefing-${item.id}`}
                    data-testid={`ambient-briefing-${item.id}`}
                    className="rounded-lg border border-cyan-500/20 bg-cyan-500/5 px-2.5 py-2 flex items-start gap-2"
                >
                    <CalendarClock
                        className="w-3.5 h-3.5 text-cyan-300 shrink-0 mt-0.5"
                        aria-hidden="true"
                    />
                    <div className="min-w-0">
                        <div className="text-[11px] text-white/85">{item.title}</div>
                        {item.rationale && (
                            <p className="text-[10px] text-white/65 mt-0.5">{item.rationale}</p>
                        )}
                    </div>
                </div>
            ))}
            {openLoops.map((loop) => (
                <div
                    key={`loop-${loop.id}`}
                    data-testid={`ambient-open-loop-${loop.id}`}
                    className="rounded-lg border border-white/10 bg-white/5 px-2.5 py-2 flex items-start gap-2"
                >
                    {loop.kind === 'waiting_on_person' ? (
                        <UserCheck
                            className="w-3.5 h-3.5 text-amber-300 shrink-0 mt-0.5"
                            aria-hidden="true"
                        />
                    ) : (
                        <ListTodo
                            className="w-3.5 h-3.5 text-emerald-300 shrink-0 mt-0.5"
                            aria-hidden="true"
                        />
                    )}
                    <div className="min-w-0">
                        <div className="text-[11px] text-white/85">{loop.topic}</div>
                        <div className="text-[10px] font-mono text-white/65 mt-0.5">
                            {loop.kind === 'waiting_on_person'
                                ? t('radar_waiting_on')
                                : t('radar_user_promised')}
                            {loop.person_hint ? ` · ${loop.person_hint}` : ''}
                            {loop.due_at ? ` · ${loop.due_at}` : ''}
                        </div>
                    </div>
                </div>
            ))}
            {watching.map((item) => (
                <div
                    key={`watch-${item.id}`}
                    className="rounded-lg border border-white/5 bg-black/20 px-2.5 py-2 flex items-start gap-2"
                >
                    <Eye className="w-3.5 h-3.5 text-white/65 shrink-0 mt-0.5" aria-hidden="true" />
                    <div className="min-w-0">
                        <div className="text-[11px] text-white/75">{item.title}</div>
                        {item.rationale && (
                            <p className="text-[10px] text-white/65 mt-0.5">{item.rationale}</p>
                        )}
                    </div>
                </div>
            ))}
        </div>
    );
};
