import { describe, it, expect } from 'vitest';
import {
    isOtpOrSensitive2FA,
    shouldForwardNotification,
} from '../../../../app/src/services/notificationFilter';

describe('Android NotificationListener Allowlist & Anti-OTP Filter', () => {
    it('blocks all notifications when allowlist is empty (default)', () => {
        expect(
            shouldForwardNotification(
                {
                    package_name: 'com.mercadopago.wallet',
                    title: 'Pagaste $5000',
                    body: 'Compra aprobada',
                },
                [],
            ),
        ).toBe(false);
    });

    it('blocks OTP and 2FA messages even for allowlisted apps', () => {
        expect(isOtpOrSensitive2FA('Código de verificación', 'Tu OTP es 482910. No compartas.')).toBe(true);
        expect(
            shouldForwardNotification(
                {
                    package_name: 'com.mercadopago.wallet',
                    title: 'Tu código de seguridad',
                    body: 'Ingresá el código 839201 para confirmar',
                },
                ['com.mercadopago.wallet'],
            ),
        ).toBe(false);
    });

    it('forwards non-OTP payment notifications from allowlisted packages', () => {
        expect(
            shouldForwardNotification(
                {
                    package_name: 'com.mercadopago.wallet',
                    title: 'Pagaste $4500 en Supermercado',
                    body: 'Compra aprobada con débito',
                },
                ['com.mercadopago.wallet'],
            ),
        ).toBe(true);
    });
});
