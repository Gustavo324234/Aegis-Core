import { describe, it, expect, beforeEach } from 'vitest';
import {
    clearClientErrors,
    getRecentClientErrors,
    recordClientError,
} from '../utils/clientDiagnostics';

describe('clientDiagnostics', () => {
    beforeEach(() => {
        clearClientErrors();
    });

    it('records and clears client errors', () => {
        recordClientError('Network timeout on /api/status');
        expect(getRecentClientErrors()).toHaveLength(1);
        expect(getRecentClientErrors()[0]).toContain('Network timeout on /api/status');

        clearClientErrors();
        expect(getRecentClientErrors()).toHaveLength(0);
    });

    it('caps the ring buffer at 50 entries', () => {
        for (let i = 1; i <= 60; i += 1) {
            recordClientError(`err-${i}`);
        }
        const recent = getRecentClientErrors();
        expect(recent).toHaveLength(50);
        expect(recent[0]).toContain('err-11');
        expect(recent[49]).toContain('err-60');
    });
});
