import { fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import { InferenceModeSelector } from '../components/settings/InferenceModeSelector';

describe('InferenceModeSelector', () => {
    beforeEach(() => {
        window.localStorage.clear();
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

    it('exposes aria-pressed for the selected mode', () => {
        render(<InferenceModeSelector />);
        expect(screen.getByRole('button', { name: 'Hybrid' }).getAttribute('aria-pressed')).toBe('true');
        fireEvent.click(screen.getByRole('button', { name: 'CloudOnly' }));
        expect(screen.getByRole('button', { name: 'CloudOnly' }).getAttribute('aria-pressed')).toBe('true');
        expect(screen.getByRole('button', { name: 'Hybrid' }).getAttribute('aria-pressed')).toBe('false');
    });
});
