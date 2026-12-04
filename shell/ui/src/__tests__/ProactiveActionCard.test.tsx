import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import { ProactiveActionCard } from '../components/proactive/ProactiveActionCard';
import { useAegisStore } from '../store/useAegisStore';
import type { ProactiveProposal } from '../store/types';

describe('ProactiveActionCard & Store', () => {
    const sampleCard: ProactiveProposal = {
        id: 42,
        kind: 'send_whatsapp',
        title: 'Enviar WhatsApp a Ana',
        rationale: 'Confirmar reunión de mañana',
        payload: {
            to_jid: '+5491122334455',
            text: 'Hola Ana, nos vemos mañana a las 10.',
        },
        priority: 'normal',
    };

    beforeEach(() => {
        vi.restoreAllMocks();
        useAegisStore.setState({ proactiveProposals: [], queuedOutbox: [] });
    });

    it('renders payload preview and approves via REST in 1 click', async () => {
        const fetchMock = vi.fn().mockResolvedValue({
            ok: true,
            json: async () => ({ success: true }),
        });
        vi.stubGlobal('fetch', fetchMock);
        const onResolved = vi.fn();

        render(
            <ProactiveActionCard
                card={sampleCard}
                tenantId="t1"
                sessionKey="sk1"
                onResolved={onResolved}
            />,
        );

        expect(screen.getByText('Enviar WhatsApp a Ana')).toBeTruthy();
        expect(screen.getByText(/→ \+5491122334455/)).toBeTruthy();

        const approveBtn = screen.getByRole('button', { name: /Enviar ahora|Send now/i });
        fireEvent.click(approveBtn);

        await waitFor(() => {
            expect(fetchMock).toHaveBeenCalledWith(
                '/api/personal/proactive/42/approve',
                expect.objectContaining({ method: 'POST' }),
            );
        });
        await waitFor(() => expect(onResolved).toHaveBeenCalledWith(42));
    });

    it('dismisses card via REST in 1 click', async () => {
        const fetchMock = vi.fn().mockResolvedValue({
            ok: true,
            json: async () => ({ success: true }),
        });
        vi.stubGlobal('fetch', fetchMock);
        const onResolved = vi.fn();

        render(
            <ProactiveActionCard
                card={sampleCard}
                tenantId="t1"
                sessionKey="sk1"
                onResolved={onResolved}
            />,
        );

        const dismissBtn = screen.getByRole('button', { name: /Descartar|Dismiss/i });
        fireEvent.click(dismissBtn);

        await waitFor(() => {
            expect(fetchMock).toHaveBeenCalledWith(
                '/api/personal/proactive/42/dismiss',
                expect.objectContaining({ method: 'POST' }),
            );
        });
    });

    it('updates store without duplicates on pushProactiveCard and removes on removeProactiveCard', () => {
        const { pushProactiveCard, removeProactiveCard } = useAegisStore.getState();
        pushProactiveCard(sampleCard);
        pushProactiveCard({ ...sampleCard, title: 'Actualizada' });

        let list = useAegisStore.getState().proactiveProposals;
        expect(list).toHaveLength(1);
        expect(list[0].title).toBe('Actualizada');

        removeProactiveCard(42);
        list = useAegisStore.getState().proactiveProposals;
        expect(list).toHaveLength(0);
    });
});
