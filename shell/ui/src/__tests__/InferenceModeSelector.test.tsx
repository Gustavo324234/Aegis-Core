import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { InferenceModeSelector } from '../components/settings/InferenceModeSelector';

describe('InferenceModeSelector', () => {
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
});
