export interface ReminderItem {
    id: number | string;
    description: string;
    status: 'pending' | 'completed' | string;
    remind_at?: string;
    due_date?: string;
    recurrence?: string;
    created_at?: string;
}

export interface ChronosEventItem {
    id: number | string;
    title: string;
    time: string;
    recurrence: string;
    urgency: 'high' | 'normal' | string;
}

export interface ReminderOccurrence {
    key: string;
    reminder: ReminderItem;
    dateKey: string;
    timeLabel: string;
    timestamp: number;
    urgency: 'high' | 'normal';
    recurrenceLabel: string | null;
    isDone: boolean;
}

export type AgendaFilter = 'today' | '7d' | 'all';

export interface CalendarDayCell {
    dateKey: string;
    dayNumber: number;
    inCurrentMonth: boolean;
}

const WEEKDAY_MAP: Record<string, number> = {
    'weekly:sun': 0,
    'weekly:mon': 1,
    'weekly:tue': 2,
    'weekly:wed': 3,
    'weekly:thu': 4,
    'weekly:fri': 5,
    'weekly:sat': 6,
};

export function formatRecurrenceLabel(rec?: string): string | null {
    if (!rec) return null;
    const map: Record<string, string> = {
        daily: 'Todos los días',
        weekdays: 'Lunes a viernes',
        weekly: 'Semanal',
        monthly: 'Mensual',
        yearly: 'Anual',
        'weekly:mon': 'Todos los lunes',
        'weekly:tue': 'Todos los martes',
        'weekly:wed': 'Todos los miércoles',
        'weekly:thu': 'Todos los jueves',
        'weekly:fri': 'Todos los viernes',
        'weekly:sat': 'Todos los sábados',
        'weekly:sun': 'Todos los domingos',
    };
    return map[rec] ?? rec;
}

export function parseReminderDate(raw?: string): Date | null {
    if (!raw) return null;
    const trimmed = raw.trim();
    if (!trimmed) return null;

    // Match YYYY-MM-DD[ HH:MM[:SS]] or YYYY-MM-DDTHH:MM[:SS]
    const m = trimmed.match(/^(\d{4})-(\d{2})-(\d{2})(?:[T ](\d{2}):(\d{2})(?::(\d{2}))?)?/);
    if (m) {
        const year = Number(m[1]);
        const month = Number(m[2]) - 1;
        const day = Number(m[3]);
        const hour = m[4] !== undefined ? Number(m[4]) : 9;
        const minute = m[5] !== undefined ? Number(m[5]) : 0;
        const second = m[6] !== undefined ? Number(m[6]) : 0;
        const d = new Date(year, month, day, hour, minute, second, 0);
        return Number.isNaN(d.getTime()) ? null : d;
    }

    const parsed = new Date(trimmed);
    return Number.isNaN(parsed.getTime()) ? null : parsed;
}

export function toDateKey(date: Date): string {
    const y = date.getFullYear();
    const m = String(date.getMonth() + 1).padStart(2, '0');
    const d = String(date.getDate()).padStart(2, '0');
    return `${y}-${m}-${d}`;
}

export function toTimeLabel(date: Date): string {
    const h = String(date.getHours()).padStart(2, '0');
    const m = String(date.getMinutes()).padStart(2, '0');
    return `${h}:${m}`;
}

function startOfDay(date: Date): Date {
    return new Date(date.getFullYear(), date.getMonth(), date.getDate(), 0, 0, 0, 0);
}

function addDays(date: Date, days: number): Date {
    const next = new Date(date);
    next.setDate(next.getDate() + days);
    return next;
}

export function computeUrgency(
    rem: ReminderItem,
    chronosUrgencyMap?: Map<string, 'high' | 'normal'>,
    now: Date = new Date(),
): 'high' | 'normal' {
    if (rem.status === 'completed') return 'normal';
    const fromApi = chronosUrgencyMap?.get(String(rem.id));
    if (fromApi === 'high' || fromApi === 'normal') return fromApi;

    const dt = parseReminderDate(rem.remind_at || rem.due_date);
    if (!dt) return 'normal';
    const diffMins = (dt.getTime() - now.getTime()) / 60_000;
    return diffMins <= 120 ? 'high' : 'normal';
}

function matchesRecurrence(rec: string, anchor: Date, candidate: Date): boolean {
    const normalized = rec.trim().toLowerCase();
    if (normalized in WEEKDAY_MAP) {
        return candidate.getDay() === WEEKDAY_MAP[normalized];
    }
    switch (normalized) {
        case 'daily':
            return true;
        case 'weekdays': {
            const dow = candidate.getDay();
            return dow >= 1 && dow <= 5;
        }
        case 'weekly':
            return candidate.getDay() === anchor.getDay();
        case 'monthly': {
            const daysInMonth = new Date(candidate.getFullYear(), candidate.getMonth() + 1, 0).getDate();
            const targetDay = Math.min(anchor.getDate(), daysInMonth);
            return candidate.getDate() === targetDay;
        }
        case 'yearly':
            return candidate.getMonth() === anchor.getMonth() && candidate.getDate() === anchor.getDate();
        default:
            return toDateKey(candidate) === toDateKey(anchor);
    }
}

export function expandRemindersForRange(
    reminders: ReminderItem[],
    rangeStart: Date,
    rangeEnd: Date,
    chronosUrgencyMap?: Map<string, 'high' | 'normal'>,
    now: Date = new Date(),
): ReminderOccurrence[] {
    const startDay = startOfDay(rangeStart);
    const endDay = startOfDay(rangeEnd);
    const results: ReminderOccurrence[] = [];

    for (const rem of reminders) {
        const rawDate = rem.remind_at || rem.due_date;
        const parsed = parseReminderDate(rawDate);
        const rec = rem.recurrence?.trim();
        const isDone = rem.status === 'completed';
        const urgency = computeUrgency(rem, chronosUrgencyMap, now);
        const recurrenceLabel = formatRecurrenceLabel(rec);

        if (!rec || isDone) {
            if (!parsed) continue;
            const day = startOfDay(parsed);
            if (day >= startDay && day <= endDay) {
                const dateKey = toDateKey(parsed);
                results.push({
                    key: `${rem.id}:${dateKey}`,
                    reminder: rem,
                    dateKey,
                    timeLabel: toTimeLabel(parsed),
                    timestamp: parsed.getTime(),
                    urgency,
                    recurrenceLabel,
                    isDone,
                });
            }
            continue;
        }

        const anchor = parsed ?? now;
        const anchorDay = startOfDay(anchor);
        const iterStart = anchorDay > startDay ? anchorDay : startDay;
        const hour = anchor.getHours();
        const minute = anchor.getMinutes();

        let cursor = new Date(iterStart);
        let guard = 0;
        while (cursor <= endDay && guard < 400) {
            if (matchesRecurrence(rec, anchorDay, cursor)) {
                const occDate = new Date(
                    cursor.getFullYear(),
                    cursor.getMonth(),
                    cursor.getDate(),
                    hour,
                    minute,
                    0,
                    0,
                );
                const dateKey = toDateKey(occDate);
                results.push({
                    key: `${rem.id}:${dateKey}`,
                    reminder: rem,
                    dateKey,
                    timeLabel: toTimeLabel(occDate),
                    timestamp: occDate.getTime(),
                    urgency:
                        dateKey === toDateKey(anchor)
                            ? urgency
                            : (occDate.getTime() - now.getTime()) / 60_000 <= 120
                              ? 'high'
                              : 'normal',
                    recurrenceLabel,
                    isDone,
                });
            }
            cursor = addDays(cursor, 1);
            guard += 1;
        }
    }

    results.sort((a, b) => a.timestamp - b.timestamp);
    return results;
}

export function buildMonthGrid(year: number, month: number): CalendarDayCell[] {
    const firstOfMonth = new Date(year, month, 1);
    // Monday-first: Monday=0 .. Sunday=6
    const startOffset = (firstOfMonth.getDay() + 6) % 7;
    const gridStart = addDays(firstOfMonth, -startOffset);
    const daysInMonth = new Date(year, month + 1, 0).getDate();
    const totalCells = startOffset + daysInMonth > 35 ? 42 : 35;

    const cells: CalendarDayCell[] = [];
    for (let i = 0; i < totalCells; i += 1) {
        const d = addDays(gridStart, i);
        cells.push({
            dateKey: toDateKey(d),
            dayNumber: d.getDate(),
            inCurrentMonth: d.getMonth() === month && d.getFullYear() === year,
        });
    }
    return cells;
}

export function filterAndGroupAgenda(
    reminders: ReminderItem[],
    filter: AgendaFilter,
    chronosUrgencyMap?: Map<string, 'high' | 'normal'>,
    now: Date = new Date(),
): {
    groups: Array<{ dateKey: string; items: ReminderOccurrence[] }>;
    undated: ReminderItem[];
} {
    const todayStart = startOfDay(now);
    const rangeStart = filter === 'all' ? addDays(todayStart, -30) : todayStart;
    const rangeEnd =
        filter === 'today'
            ? todayStart
            : filter === '7d'
              ? addDays(todayStart, 6)
              : addDays(todayStart, 60);

    const occurrences = expandRemindersForRange(reminders, rangeStart, rangeEnd, chronosUrgencyMap, now);
    const byDay = new Map<string, ReminderOccurrence[]>();
    for (const occ of occurrences) {
        const list = byDay.get(occ.dateKey) ?? [];
        list.push(occ);
        byDay.set(occ.dateKey, list);
    }

    const groups = Array.from(byDay.entries())
        .sort(([a], [b]) => a.localeCompare(b))
        .map(([dateKey, items]) => ({ dateKey, items }));

    const undated =
        filter === 'all'
            ? reminders.filter((r) => !parseReminderDate(r.remind_at || r.due_date) && !r.recurrence)
            : [];

    return { groups, undated };
}
