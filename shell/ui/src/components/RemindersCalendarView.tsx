import React, { useMemo, useState } from 'react';
import { Calendar, Check, ChevronLeft, ChevronRight, ListChecks, Trash2 } from 'lucide-react';
import { clsx, type ClassValue } from 'clsx';
import { twMerge } from 'tailwind-merge';
import { useTranslation } from '../i18n';
import {
    buildMonthGrid,
    expandRemindersForRange,
    filterAndGroupAgenda,
    formatRecurrenceLabel,
    toDateKey,
    type AgendaFilter,
    type ReminderItem,
    type ReminderOccurrence,
} from '../utils/reminderCalendar';

function cn(...inputs: ClassValue[]) {
    return twMerge(clsx(inputs));
}

export type RemindersDisplayMode = 'month' | 'agenda' | 'list';

interface RemindersCalendarViewProps {
    reminders: ReminderItem[];
    chronosUrgencyMap: Map<string, 'high' | 'normal'>;
    onComplete: (id: number | string) => Promise<void> | void;
    onDelete: (id: number | string) => Promise<void> | void;
}

const WEEKDAY_HEADERS = ['Lu', 'Ma', 'Mi', 'Ju', 'Vi', 'Sa', 'Do'];

function formatDayHeading(dateKey: string): string {
    const [y, m, d] = dateKey.split('-').map(Number);
    if (!y || !m || !d) return dateKey;
    const dt = new Date(y, m - 1, d);
    return dt.toLocaleDateString(undefined, {
        weekday: 'short',
        day: 'numeric',
        month: 'short',
    });
}

function OccurrenceRow({
    occ,
    onComplete,
    onDelete,
}: {
    occ: ReminderOccurrence;
    onComplete: (id: number | string) => Promise<void> | void;
    onDelete: (id: number | string) => Promise<void> | void;
}) {
    const isHigh = occ.urgency === 'high' && !occ.isDone;
    return (
        <div
            className={cn(
                'p-2.5 rounded-xl border flex items-start gap-2.5 text-xs',
                isHigh
                    ? 'bg-amber-500/[0.08] border-amber-400/30'
                    : 'bg-white/[0.04] border-white/5',
                occ.isDone && 'opacity-50',
            )}
        >
            <ListChecks
                className={cn(
                    'w-3.5 h-3.5 mt-0.5 shrink-0',
                    occ.isDone ? 'text-emerald-400' : isHigh ? 'text-amber-400' : 'text-aegis-cyan',
                )}
            />
            <div className="min-w-0 flex-1">
                <div className={cn('text-white/90', occ.isDone && 'line-through')}>
                    {occ.reminder.description}
                </div>
                <div className="flex flex-wrap items-center gap-1.5 mt-1 text-[10px] font-mono text-white/50">
                    <span>{occ.timeLabel}</span>
                    {isHigh && (
                        <span className="px-1.5 py-0.5 rounded bg-amber-500/15 border border-amber-400/30 text-amber-300">
                            Urgente
                        </span>
                    )}
                    {occ.recurrenceLabel && (
                        <span className="px-1.5 py-0.5 rounded bg-aegis-cyan/10 border border-aegis-cyan/25 text-aegis-cyan">
                            {occ.recurrenceLabel}
                        </span>
                    )}
                </div>
            </div>
            <div className="flex items-center gap-1 shrink-0">
                {!occ.isDone && (
                    <button
                        onClick={() => {
                            void onComplete(occ.reminder.id);
                        }}
                        className="p-1.5 rounded-lg text-white/45 hover:text-emerald-400 hover:bg-emerald-500/10 transition-colors"
                        title="Completar"
                    >
                        <Check className="w-3.5 h-3.5" />
                    </button>
                )}
                <button
                    onClick={() => {
                        void onDelete(occ.reminder.id);
                    }}
                    className="p-1.5 rounded-lg text-white/45 hover:text-red-400 hover:bg-red-500/10 transition-colors"
                    title="Eliminar"
                >
                    <Trash2 className="w-3.5 h-3.5" />
                </button>
            </div>
        </div>
    );
}

export const RemindersCalendarView: React.FC<RemindersCalendarViewProps> = ({
    reminders,
    chronosUrgencyMap,
    onComplete,
    onDelete,
}) => {
    const { t } = useTranslation();
    const [mode, setMode] = useState<RemindersDisplayMode>('agenda');
    const [agendaFilter, setAgendaFilter] = useState<AgendaFilter>('7d');

    const now = new Date();
    const todayKey = toDateKey(now);
    const [cursorYear, setCursorYear] = useState(now.getFullYear());
    const [cursorMonth, setCursorMonth] = useState(now.getMonth());
    const [selectedDayKey, setSelectedDayKey] = useState<string>(todayKey);

    const monthGrid = useMemo(
        () => buildMonthGrid(cursorYear, cursorMonth),
        [cursorYear, cursorMonth],
    );

    const monthOccurrences = useMemo(() => {
        if (monthGrid.length === 0) return [];
        const [sy, sm, sd] = monthGrid[0].dateKey.split('-').map(Number);
        const [ey, em, ed] = monthGrid[monthGrid.length - 1].dateKey.split('-').map(Number);
        return expandRemindersForRange(
            reminders,
            new Date(sy, sm - 1, sd),
            new Date(ey, em - 1, ed),
            chronosUrgencyMap,
        );
    }, [reminders, monthGrid, chronosUrgencyMap]);

    const occurrencesByDay = useMemo(() => {
        const map = new Map<string, ReminderOccurrence[]>();
        for (const occ of monthOccurrences) {
            const list = map.get(occ.dateKey) ?? [];
            list.push(occ);
            map.set(occ.dateKey, list);
        }
        return map;
    }, [monthOccurrences]);

    const agendaData = useMemo(
        () => filterAndGroupAgenda(reminders, agendaFilter, chronosUrgencyMap),
        [reminders, agendaFilter, chronosUrgencyMap],
    );

    const monthTitle = new Date(cursorYear, cursorMonth, 1).toLocaleDateString(undefined, {
        month: 'long',
        year: 'numeric',
    });

    const shiftMonth = (delta: number) => {
        const next = new Date(cursorYear, cursorMonth + delta, 1);
        setCursorYear(next.getFullYear());
        setCursorMonth(next.getMonth());
    };

    const selectedDayItems = occurrencesByDay.get(selectedDayKey) ?? [];

    return (
        <div className="space-y-3">
            {/* Mode toggle */}
            <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="inline-flex items-center rounded-xl bg-white/[0.04] border border-white/10 p-0.5 text-[11px] font-mono">
                    {([
                        { id: 'month', label: t('reminders_view_month') },
                        { id: 'agenda', label: t('reminders_view_agenda') },
                        { id: 'list', label: t('reminders_view_list') },
                    ] as const).map((tab) => (
                        <button
                            key={tab.id}
                            onClick={() => setMode(tab.id)}
                            className={cn(
                                'px-2.5 py-1 rounded-lg transition-colors',
                                mode === tab.id
                                    ? 'bg-aegis-cyan/20 text-aegis-cyan border border-aegis-cyan/30'
                                    : 'text-white/55 hover:text-white',
                            )}
                        >
                            {tab.label}
                        </button>
                    ))}
                </div>

                {mode === 'agenda' && (
                    <div className="inline-flex items-center gap-1 text-[10px] font-mono">
                        {([
                            { id: 'today', label: t('reminders_filter_today') },
                            { id: '7d', label: t('reminders_filter_7d') },
                            { id: 'all', label: t('reminders_filter_all') },
                        ] as const).map((f) => (
                            <button
                                key={f.id}
                                onClick={() => setAgendaFilter(f.id)}
                                className={cn(
                                    'px-2 py-1 rounded-lg border transition-colors',
                                    agendaFilter === f.id
                                        ? 'bg-white/10 border-white/25 text-white'
                                        : 'bg-white/[0.02] border-white/5 text-white/50 hover:text-white/80',
                                )}
                            >
                                {f.label}
                            </button>
                        ))}
                    </div>
                )}

                {mode === 'month' && (
                    <div className="flex items-center gap-1.5 text-xs font-mono text-white/80">
                        <button
                            onClick={() => shiftMonth(-1)}
                            className="p-1 rounded-lg bg-white/[0.04] border border-white/10 hover:bg-white/10 text-white/70"
                            aria-label="Mes anterior"
                        >
                            <ChevronLeft className="w-3.5 h-3.5" />
                        </button>
                        <span className="min-w-[120px] text-center capitalize">{monthTitle}</span>
                        <button
                            onClick={() => shiftMonth(1)}
                            className="p-1 rounded-lg bg-white/[0.04] border border-white/10 hover:bg-white/10 text-white/70"
                            aria-label="Mes siguiente"
                        >
                            <ChevronRight className="w-3.5 h-3.5" />
                        </button>
                    </div>
                )}
            </div>

            {/* Month Grid */}
            {mode === 'month' && (
                <div className="space-y-3">
                    <div className="grid grid-cols-7 gap-1 text-[10px] font-mono text-white/40 text-center">
                        {WEEKDAY_HEADERS.map((h) => (
                            <div key={h} className="py-1">
                                {h}
                            </div>
                        ))}
                    </div>
                    <div className="grid grid-cols-7 gap-1">
                        {monthGrid.map((cell) => {
                            const items = occurrencesByDay.get(cell.dateKey) ?? [];
                            const visible = items.slice(0, 3);
                            const extra = items.length - visible.length;
                            const isToday = cell.dateKey === todayKey;
                            const isSelected = cell.dateKey === selectedDayKey;

                            return (
                                <button
                                    key={cell.dateKey}
                                    type="button"
                                    onClick={() => setSelectedDayKey(cell.dateKey)}
                                    className={cn(
                                        'min-h-[72px] p-1.5 rounded-xl border text-left flex flex-col gap-1 transition-colors',
                                        cell.inCurrentMonth
                                            ? 'bg-white/[0.03] border-white/10'
                                            : 'bg-white/[0.01] border-white/5 opacity-45',
                                        isToday && 'border-aegis-cyan/50',
                                        isSelected && 'ring-1 ring-aegis-cyan bg-aegis-cyan/[0.07]',
                                    )}
                                >
                                    <span
                                        className={cn(
                                            'text-[10px] font-mono',
                                            isToday ? 'text-aegis-cyan font-bold' : 'text-white/65',
                                        )}
                                    >
                                        {cell.dayNumber}
                                    </span>
                                    <div className="space-y-0.5 w-full overflow-hidden">
                                        {visible.map((occ) => {
                                            const isHigh = occ.urgency === 'high' && !occ.isDone;
                                            return (
                                                <div
                                                    key={occ.key}
                                                    className={cn(
                                                        'px-1 py-0.5 rounded text-[9px] truncate font-mono',
                                                        occ.isDone
                                                            ? 'bg-white/5 text-white/35 line-through'
                                                            : isHigh
                                                              ? 'bg-amber-500/20 text-amber-200 border border-amber-400/30'
                                                              : 'bg-aegis-cyan/15 text-aegis-cyan border border-aegis-cyan/25',
                                                    )}
                                                    title={`${occ.timeLabel} ${occ.reminder.description}`}
                                                >
                                                    {occ.reminder.description}
                                                </div>
                                            );
                                        })}
                                        {extra > 0 && (
                                            <div className="text-[9px] font-mono text-white/50 pl-0.5">
                                                {t('reminders_more_chips', { count: String(extra) })}
                                            </div>
                                        )}
                                    </div>
                                </button>
                            );
                        })}
                    </div>

                    {/* Selected day detail */}
                    <div className="p-3 rounded-xl bg-white/[0.03] border border-white/10 space-y-2">
                        <div className="flex items-center gap-2 text-xs font-mono text-white/75">
                            <Calendar className="w-3.5 h-3.5 text-aegis-cyan" />
                            <span className="capitalize">{formatDayHeading(selectedDayKey)}</span>
                        </div>
                        {selectedDayItems.length === 0 ? (
                            <p className="text-xs text-white/45 font-mono">{t('reminders_day_empty')}</p>
                        ) : (
                            <div className="space-y-1.5">
                                {selectedDayItems.map((occ) => (
                                    <OccurrenceRow
                                        key={occ.key}
                                        occ={occ}
                                        onComplete={onComplete}
                                        onDelete={onDelete}
                                    />
                                ))}
                            </div>
                        )}
                    </div>
                </div>
            )}

            {/* Agenda View */}
            {mode === 'agenda' && (
                <div className="space-y-3">
                    {agendaData.groups.length === 0 && agendaData.undated.length === 0 ? (
                        <p className="text-xs text-white/45 font-mono py-4">
                            {t('reminders_agenda_empty')}
                        </p>
                    ) : (
                        <>
                            {agendaData.groups.map((group) => (
                                <div key={group.dateKey} className="space-y-1.5">
                                    <div className="text-[11px] font-mono uppercase tracking-wider text-aegis-cyan/80 capitalize">
                                        {group.dateKey === todayKey
                                            ? `${t('reminders_filter_today')} · ${formatDayHeading(group.dateKey)}`
                                            : formatDayHeading(group.dateKey)}
                                    </div>
                                    <div className="space-y-1.5">
                                        {group.items.map((occ) => (
                                            <OccurrenceRow
                                                key={occ.key}
                                                occ={occ}
                                                onComplete={onComplete}
                                                onDelete={onDelete}
                                            />
                                        ))}
                                    </div>
                                </div>
                            ))}
                            {agendaData.undated.length > 0 && (
                                <div className="space-y-1.5">
                                    <div className="text-[11px] font-mono uppercase tracking-wider text-white/45">
                                        {t('reminders_undated')}
                                    </div>
                                    {agendaData.undated.map((rem, idx) => (
                                        <div
                                            key={rem.id ?? idx}
                                            className="p-2.5 rounded-xl bg-white/[0.04] border border-white/5 flex items-center justify-between gap-2 text-xs"
                                        >
                                            <span className="text-white/85 truncate">{rem.description}</span>
                                            {rem.status !== 'completed' && (
                                                <button
                                                    onClick={() => {
                                                        void onComplete(rem.id);
                                                    }}
                                                    className="p-1.5 rounded-lg text-white/45 hover:text-emerald-400 hover:bg-emerald-500/10"
                                                    title="Completar"
                                                >
                                                    <Check className="w-3.5 h-3.5" />
                                                </button>
                                            )}
                                        </div>
                                    ))}
                                </div>
                            )}
                        </>
                    )}
                </div>
            )}

            {/* Classic Flat List View */}
            {mode === 'list' && (
                <div className="space-y-2">
                    {reminders.map((rem, idx) => {
                        const when = rem.remind_at || rem.due_date;
                        const recLabel = formatRecurrenceLabel(rem.recurrence);
                        const isDone = rem.status === 'completed';
                        return (
                            <div
                                key={rem.id ?? idx}
                                className={cn(
                                    'p-3 rounded-xl bg-white/[0.04] border border-white/5 flex items-start gap-3 text-xs',
                                    isDone && 'opacity-50',
                                )}
                            >
                                <ListChecks
                                    className={cn(
                                        'w-4 h-4 mt-0.5 shrink-0',
                                        isDone ? 'text-emerald-400' : 'text-aegis-cyan',
                                    )}
                                />
                                <div className="min-w-0 flex-1">
                                    <div className={cn('text-white/90', isDone && 'line-through')}>
                                        {rem.description}
                                    </div>
                                    <div className="flex flex-wrap items-center gap-2 mt-1 text-[10px] font-mono text-white/45">
                                        {when && <span>{when}</span>}
                                        {recLabel && (
                                            <span className="px-1.5 py-0.5 rounded bg-aegis-cyan/10 border border-aegis-cyan/25 text-aegis-cyan">
                                                {recLabel}
                                            </span>
                                        )}
                                    </div>
                                </div>
                                <div className="flex items-center gap-1 shrink-0">
                                    {!isDone && (
                                        <button
                                            onClick={() => {
                                                void onComplete(rem.id);
                                            }}
                                            className="p-1.5 rounded-lg text-white/45 hover:text-emerald-400 hover:bg-emerald-500/10 transition-colors"
                                            title="Completar"
                                        >
                                            <Check className="w-3.5 h-3.5" />
                                        </button>
                                    )}
                                    <button
                                        onClick={() => {
                                            void onDelete(rem.id);
                                        }}
                                        className="p-1.5 rounded-lg text-white/45 hover:text-red-400 hover:bg-red-500/10 transition-colors"
                                        title="Eliminar"
                                    >
                                        <Trash2 className="w-3.5 h-3.5" />
                                    </button>
                                </div>
                            </div>
                        );
                    })}
                </div>
            )}
        </div>
    );
};
