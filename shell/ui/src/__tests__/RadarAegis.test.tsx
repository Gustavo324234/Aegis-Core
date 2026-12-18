import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import { CompositeActionCard } from '../components/proactive/CompositeActionCard';
import { ResolvedByAegisList } from '../components/proactive/ResolvedByAegisList';
import { AnticipatorySettingsCard } from '../components/proactive/AnticipatorySettingsCard';
import { RadarPanel } from '../components/proactive/RadarPanel';
import { useAegisStore } from '../store/useAegisStore';
import type { RadarActionItem, RadarResolvedItem } from '../components/proactive/radarTypes';

const sampleItem: RadarActionItem = {
    id: 7,
    kind: 'composite_plan',
    title: 'Choque mañana 10:00',
    rationale: 'Hueco libre encontrado 11:30',
    status: 'prepared',
    score: 0.82,
    delivery_tier: 'active_push',
    proposal_id: 12,
    expires_at: '2999-01-01 10:00:00',
    composite_plan: {
        steps: [
            { kind: 'reschedule_calendar_event', payload: { start: '11:30' } },
            { kind: 'send_whatsapp', payload: { text: 'Hola Ana, nos vemos mañana a las 10.' } },
        ],
    },
};

const sampleResolved: RadarResolvedItem = {
    id: 4,
    kind: 'log_expense',
    title: 'Gasto registrado: Supermercado',
    status: 'auto_executed',
    undo_id: 9,
    undo_status: 'available',
    undo_expires_at: '2999-01-01 10:00:00',
    reversible: true,
};

describe('Radar de Aegis UI (CORE-472)', () => {
    beforeEach(() => {
        vi.restoreAllMocks();
        useAegisStore.setState({ tenantId: 't1', sessionKey: 'sk1' });
    });

    it('renders composite steps, edits the draft and approves in 1 click with override_payload', async () => {
        const fetchMock = vi.fn().mockResolvedValue({
            ok: true,
            json: async () => ({ success: true }),
        });
        vi.stubGlobal('fetch', fetchMock);
        const onResolved = vi.fn();

        render(
            <CompositeActionCard
                item={sampleItem}
                tenantId="t1"
                sessionKey="sk1"
                onResolved={onResolved}
            />,
        );

        expect(screen.getByText('Choque mañana 10:00')).toBeTruthy();
        expect(screen.getByText(/1\. reschedule_calendar_event/)).toBeTruthy();
        expect(screen.getByText(/2\. send_whatsapp/)).toBeTruthy();

        const textarea = screen.getByTestId('composite-step-text-7-1') as HTMLTextAreaElement;
        expect(textarea.getAttribute('aria-label')).toMatch(/Texto editable|Editable text/i);
        fireEvent.change(textarea, { target: { value: 'Hola Ana, nos vemos a las 11:30.' } });
        const timeInput = screen.getByTestId('composite-step-time-7-0') as HTMLInputElement;
        expect(timeInput.getAttribute('aria-label')).toMatch(/Hora o fecha|Time or date/i);
        fireEvent.change(timeInput, { target: { value: '12:00' } });

        fireEvent.click(screen.getByRole('button', { name: /Ejecutar plan|Execute plan/i }));

        await waitFor(() => {
            expect(fetchMock).toHaveBeenCalledWith(
                '/api/personal/proactive/12/approve',
                expect.objectContaining({ method: 'POST' }),
            );
        });
        const init = fetchMock.mock.calls[0][1] as RequestInit;
        const body = JSON.parse(String(init.body));
        expect(body.override_payload.steps[0]).toEqual({ index: 0, payload: { start: '12:00' } });
        expect(body.override_payload.steps[1]).toEqual({
            index: 1,
            payload: { text: 'Hola Ana, nos vemos a las 11:30.' },
        });
        await waitFor(() => expect(onResolved).toHaveBeenCalledWith(12));
    });

    it('blocks approval of an expired composite card', () => {
        const expiredItem: RadarActionItem = {
            ...sampleItem,
            expires_at: '2000-01-01 00:00:00',
        };
        render(
            <CompositeActionCard
                item={expiredItem}
                tenantId="t1"
                sessionKey="sk1"
                onResolved={vi.fn()}
            />,
        );
        const button = screen.getByRole('button', { name: /Ejecutar plan|Execute plan/i });
        expect(button.hasAttribute('disabled')).toBe(true);
        expect(screen.getByText(/Tarjeta vencida|Card expired/i)).toBeTruthy();
    });

    it('reverts a resolved action in 1 click via POST /proactive/undo/:id', async () => {
        const fetchMock = vi.fn().mockResolvedValue({
            ok: true,
            json: async () => ({ success: true, status: 'undone' }),
        });
        vi.stubGlobal('fetch', fetchMock);
        const onUndone = vi.fn();

        render(
            <ResolvedByAegisList
                items={[sampleResolved]}
                tenantId="t1"
                sessionKey="sk1"
                onUndone={onUndone}
            />,
        );

        expect(screen.getByText('Gasto registrado: Supermercado').getAttribute('title')).toBe(
            'Gasto registrado: Supermercado',
        );
        const undoButton = screen.getByTestId('undo-btn-4');
        expect(undoButton.getAttribute('aria-label')).toContain('Gasto registrado: Supermercado');
        fireEvent.click(undoButton);

        await waitFor(() => {
            expect(fetchMock).toHaveBeenCalledWith(
                '/api/personal/proactive/undo/9',
                expect.objectContaining({ method: 'POST' }),
            );
        });
        await waitFor(() => expect(onUndone).toHaveBeenCalledWith(4));
    });

    it('exposes accessible radar header controls and clear loading/error states', async () => {
        let resolveFetch: ((value: unknown) => void) | undefined;
        const fetchMock = vi.fn().mockImplementation(
            () =>
                new Promise<unknown>((resolve) => {
                    resolveFetch = resolve;
                }),
        );
        vi.stubGlobal('fetch', fetchMock);

        render(<RadarPanel />);

        const expandButton = screen.getByRole('button', {
            name: /Radar de Aegis|Aegis Radar/i,
        });
        expect(expandButton.getAttribute('aria-expanded')).toBe('true');
        expect(
            screen.getByRole('button', { name: /Actualizar Radar|Refresh Radar/i }),
        ).toBeTruthy();
        expect(screen.getByRole('status').textContent).toMatch(/Cargando Radar|Loading Radar/i);

        fireEvent.click(expandButton);
        expect(expandButton.getAttribute('aria-expanded')).toBe('false');
        fireEvent.click(expandButton);
        expect(expandButton.getAttribute('aria-expanded')).toBe('true');

        resolveFetch?.({ ok: false, status: 500, json: async () => ({ error: 'Fallo simulado' }) });
        await waitFor(() => {
            expect(screen.getByRole('alert').textContent).toContain('Fallo simulado');
        });
        expect(screen.getByRole('button', { name: /Reintentar|Retry/i })).toBeTruthy();
    });

    it('changes anticipatory_mode and creates a standing order from a template', async () => {
        const calls: { url: string; method: string; body?: string }[] = [];
        const fetchMock = vi.fn().mockImplementation(async (url: string, init?: RequestInit) => {
            calls.push({
                url,
                method: init?.method || 'GET',
                body: typeof init?.body === 'string' ? init.body : undefined,
            });
            if (url === '/api/personal/proactive/anticipatory-settings' && (!init?.method || init.method === 'GET')) {
                return {
                    ok: true,
                    json: async () => ({
                        mode: 'active',
                        thresholds: { min_ambient_score: 0.45, min_contextual_score: 0.65, min_push_score: 0.8 },
                    }),
                };
            }
            if (url === '/api/personal/proactive/anticipatory-settings' && init?.method === 'PUT') {
                return {
                    ok: true,
                    json: async () => ({
                        success: true,
                        settings: {
                            mode: 'shadow',
                            thresholds: { min_ambient_score: 0.45, min_contextual_score: 0.65, min_push_score: 0.8 },
                        },
                    }),
                };
            }
            if (url === '/api/personal/proactive/standing-orders') {
                return {
                    ok: true,
                    json: async () => ({ standing_orders: [], settings: {} }),
                };
            }
            return { ok: true, json: async () => ({ success: true }) };
        });
        vi.stubGlobal('fetch', fetchMock);

        render(<AnticipatorySettingsCard />);

        await waitFor(() => {
            expect(fetchMock).toHaveBeenCalledWith(
                '/api/personal/proactive/anticipatory-settings',
                expect.anything(),
            );
        });

        fireEvent.click(screen.getByTestId('radar-mode-shadow'));
        fireEvent.click(screen.getByRole('button', { name: /Guardar|Save/i }));

        await waitFor(() => {
            const put = calls.find(
                (c) => c.url === '/api/personal/proactive/anticipatory-settings' && c.method === 'PUT',
            );
            expect(put).toBeTruthy();
            expect(JSON.parse(String(put?.body)).mode).toBe('shadow');
        });

        const template = screen.getByRole('button', {
            name: /Auto-registrar gastos bancarios chicos|Auto-log small bank expenses/i,
        });
        fireEvent.click(template);

        await waitFor(() => {
            const post = calls.find(
                (c) => c.url === '/api/personal/proactive/standing-orders' && c.method === 'POST',
            );
            expect(post).toBeTruthy();
            const body = JSON.parse(String(post?.body));
            expect(body.trigger_kind).toBe('log_expense');
            expect(body.mode).toBe('auto_execute_with_undo');
        });
    });
});
