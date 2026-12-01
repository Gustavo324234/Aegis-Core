import { describe, expect, it } from 'vitest';
import {
    buildMonthGrid,
    computeUrgency,
    expandRemindersForRange,
    filterAndGroupAgenda,
    parseReminderDate,
    type ReminderItem,
} from '../utils/reminderCalendar';

describe('reminderCalendar (CORE-433)', () => {
    it('parses YYYY-MM-DD HH:MM dates cleanly', () => {
        const dt = parseReminderDate('2026-12-03 14:30');
        expect(dt).not.toBeNull();
        expect(dt?.getFullYear()).toBe(2026);
        expect(dt?.getMonth()).toBe(11);
        expect(dt?.getDate()).toBe(3);
        expect(dt?.getHours()).toBe(14);
        expect(dt?.getMinutes()).toBe(30);
    });

    it('expands daily and weekday recurring reminders across a month range', () => {
        const reminders: ReminderItem[] = [
            {
                id: 1,
                description: 'Tomar medicación',
                status: 'pending',
                remind_at: '2026-12-01 09:00',
                recurrence: 'daily',
            },
            {
                id: 2,
                description: 'Revisar métricas',
                status: 'pending',
                remind_at: '2026-12-01 10:00',
                recurrence: 'weekly:thu',
            },
        ];

        const occs = expandRemindersForRange(
            reminders,
            new Date(2026, 11, 1),
            new Date(2026, 11, 7),
            undefined,
            new Date(2026, 11, 1, 8, 0),
        );

        const dailyOccs = occs.filter((o) => o.reminder.id === 1);
        const thuOccs = occs.filter((o) => o.reminder.id === 2);

        expect(dailyOccs).toHaveLength(7);
        // Dec 3, 2026 is Thursday
        expect(thuOccs.map((o) => o.dateKey)).toEqual(['2026-12-03']);
    });

    it('uses chronos urgency map and falls back to <= 120m threshold', () => {
        const now = new Date(2026, 11, 1, 12, 0);
        const soon: ReminderItem = {
            id: 10,
            description: 'Llamar a Guada',
            status: 'pending',
            remind_at: '2026-12-01 13:30',
        };
        const later: ReminderItem = {
            id: 11,
            description: 'Pagar expensas',
            status: 'pending',
            remind_at: '2026-12-02 18:00',
        };

        expect(computeUrgency(soon, undefined, now)).toBe('high');
        expect(computeUrgency(later, undefined, now)).toBe('normal');

        const apiMap = new Map<string, 'high' | 'normal'>([['11', 'high']]);
        expect(computeUrgency(later, apiMap, now)).toBe('high');
    });

    it('groups agenda by day and filters today vs 7d', () => {
        const now = new Date(2026, 11, 1, 9, 0);
        const reminders: ReminderItem[] = [
            { id: 1, description: 'Hoy', status: 'pending', remind_at: '2026-12-01 11:00' },
            { id: 2, description: 'Pasado mañana', status: 'pending', remind_at: '2026-12-03 15:00' },
            { id: 3, description: 'En dos semanas', status: 'pending', remind_at: '2026-12-15 10:00' },
        ];

        const today = filterAndGroupAgenda(reminders, 'today', undefined, now);
        expect(today.groups.map((g) => g.dateKey)).toEqual(['2026-12-01']);

        const week = filterAndGroupAgenda(reminders, '7d', undefined, now);
        expect(week.groups.map((g) => g.dateKey)).toEqual(['2026-12-01', '2026-12-03']);

        const all = filterAndGroupAgenda(reminders, 'all', undefined, now);
        expect(all.groups.map((g) => g.dateKey)).toEqual(['2026-12-01', '2026-12-03', '2026-12-15']);
    });

    it('builds a 7-column Monday-first month grid', () => {
        const grid = buildMonthGrid(2026, 11); // Dec 2026
        expect(grid.length % 7).toBe(0);
        expect(grid.some((c) => c.dateKey === '2026-12-01' && c.inCurrentMonth)).toBe(true);
        expect(grid.some((c) => c.dateKey === '2026-12-31' && c.inCurrentMonth)).toBe(true);
    });
});
