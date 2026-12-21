import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { InferenceModeSelector } from '../components/settings/InferenceModeSelector';

describe('InferenceModeSelector', () => {
    afterEach(() => {
        window.localStorage.clear();
        vi.restoreAllMocks();
    });

    it('renders three inference modes', () => {
        render(<InferenceModeSelector />);
        expect(screen.getByText('LocalOnly')).toBeInTheDocument();
        expect(screen.getByText('Hybrid')).toBeInTheDocument();
        expect(screen.getByText('CloudOnly')).toBeInTheDocument();
    });

    it('switches mode on click', () => {
        render(<InferenceModeSelector />);
        fireEvent.click(screen.getByText('CloudOnly'));
        expect(screen.getByText(/Modo actual: CloudOnly/)).toBeInTheDocument();
    });

    it('updates aria-pressed when selecting a mode', () => {
        render(<InferenceModeSelector />);
        expect(screen.getByRole('button', { name: 'Hybrid' }).getAttribute('aria-pressed')).toBe('true');
        fireEvent.click(screen.getByRole('button', { name: 'CloudOnly' }));
        expect(screen.getByRole('button', { name: 'CloudOnly' }).getAttribute('aria-pressed')).toBe('true');
    });

    it('hydrates status from backend and shows degraded suggested action', async () => {
        const fetchMock = vi.fn().mockResolvedValueOnce({
            ok: true,
            json: async () => ({
                mode: 'LocalOnly',
                model_pref: 'LocalOnly',
                local_runtime_healthy: false,
                local_models_count: 0,
                local_tool_capable_count: 0,
                cloud_models_count: 5,
                suggested_action: 'Iniciá Ollama o descargá un modelo local, o cambiá a modo Hybrid/CloudOnly.',
            }),
        });
        vi.stubGlobal('fetch', fetchMock);

        render(<InferenceModeSelector tenantId="alice" sessionKey="key-123" />);

        await waitFor(() => {
            expect(screen.getByText('Local no disponible')).toBeInTheDocument();
        });
        expect(screen.getByRole('status')).toHaveTextContent(/Iniciá Ollama/);
        expect(screen.getByRole('button', { name: 'LocalOnly' }).getAttribute('aria-pressed')).toBe('true');
    });

    it('persists mode selection via PUT when credentials are provided', async () => {
        const fetchMock = vi
            .fn()
            .mockResolvedValueOnce({
                ok: true,
                json: async () => ({
                    mode: 'Hybrid',
                    model_pref: 'HybridSmart',
                    local_runtime_healthy: true,
                    local_models_count: 2,
                    local_tool_capable_count: 1,
                    cloud_models_count: 4,
                    suggested_action: null,
                }),
            })
            .mockResolvedValueOnce({
                ok: true,
                json: async () => ({
                    mode: 'CloudOnly',
                    model_pref: 'CloudOnly',
                    local_runtime_healthy: true,
                    local_models_count: 2,
                    local_tool_capable_count: 1,
                    cloud_models_count: 4,
                    suggested_action: null,
                }),
            });
        vi.stubGlobal('fetch', fetchMock);

        render(<InferenceModeSelector tenantId="alice" sessionKey="key-123" />);

        await waitFor(() => {
            expect(screen.getByText('Local saludable (2 modelos)')).toBeInTheDocument();
        });

        fireEvent.click(screen.getByRole('button', { name: 'CloudOnly' }));

        await waitFor(() => {
            expect(fetchMock).toHaveBeenCalledWith(
                '/api/router/inference-mode',
                expect.objectContaining({
                    method: 'PUT',
                    body: JSON.stringify({ mode: 'CloudOnly' }),
                }),
            );
        });
        expect(screen.getByText(/Modo actual: CloudOnly/)).toBeInTheDocument();
    });
});
