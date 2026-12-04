import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import { BrowserLivePill } from '../components/browser/BrowserLivePill';
import { scalePointerToViewport } from '../components/browser/IntegratedBrowserPanel';
import { CustomPanelsGrid } from '../components/panels/CustomPanelsGrid';
import { useAegisStore } from '../store/useAegisStore';

describe('Integrated Browser & Custom Panels (EPIC 67)', () => {
    beforeEach(() => {
        vi.restoreAllMocks();
        useAegisStore.setState({
            tenantId: 't1',
            sessionKey: 'sk1',
            browserActive: false,
            browserPanelOpen: false,
            browserUrl: '',
            browserControlMode: 'agent',
            browserAgentStep: '',
            browserScreencastFrame: null,
        });
    });

    it('renders BrowserLivePill with takeover alert and expands panel on click', () => {
        useAegisStore.setState({
            browserActive: true,
            browserPanelOpen: false,
            browserUrl: 'https://bank.example.com/auth',
            browserControlMode: 'waiting_user_takeover',
            browserAgentStep: 'Pausado por 2FA',
        });

        render(<BrowserLivePill />);
        expect(screen.getByTestId('browser-live-pill')).toBeTruthy();

        const btn = screen.getByRole('button', { name: /Expandir navegador|Expand browser/i });
        fireEvent.click(btn);
        expect(useAegisStore.getState().browserPanelOpen).toBe(true);
    });

    it('transitions controlMode cleanly between agent and user in browserSlice', () => {
        useAegisStore.getState().browserTakeControl();
        expect(useAegisStore.getState().browserControlMode).toBe('user');
        useAegisStore.getState().browserReleaseControl();
        expect(useAegisStore.getState().browserControlMode).toBe('agent');
    });

    it('scales pointer coordinates proportionally to 1280x800 viewport', () => {
        const pt = scalePointerToViewport(320, 200, {
            left: 0,
            top: 0,
            width: 640,
            height: 400,
        });
        expect(pt).toEqual({ x: 640, y: 400 });
    });

    it('renders CustomPanelsGrid from hydrated /api/personal/panels', async () => {
        const fetchMock = vi.fn().mockResolvedValue({
            ok: true,
            json: async () => ({
                panels: [
                    {
                        id: 1,
                        title: 'Presupuesto Mensual',
                        icon: 'Wallet',
                        spec: {
                            blocks: [
                                {
                                    type: 'budget_progress',
                                    label: 'Comida',
                                    category: 'comida',
                                    limit_amount: 200000,
                                    spent_amount: 50000,
                                },
                            ],
                        },
                    },
                ],
            }),
        });
        vi.stubGlobal('fetch', fetchMock);

        render(<CustomPanelsGrid />);
        await waitFor(() => expect(screen.getByText('Presupuesto Mensual')).toBeTruthy());
        expect(screen.getByText(/25%/)).toBeTruthy();
    });
});
