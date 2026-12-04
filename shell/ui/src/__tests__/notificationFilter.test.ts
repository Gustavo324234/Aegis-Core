import { describe, it, expect } from 'vitest';

const OTP_CODE_REGEX = /\b\d{4,8}\b/;
const OTP_KEYWORDS = [
    'código',
    'codigo',
    'code',
    'otp',
    'token',
    'clave',
    'verificación',
    'verificacion',
    '2fa',
    'no compartas',
    'do not share',
    'pin de seguridad',
];

function isOtpOrSensitive2FA(title: string, body: string): boolean {
    const combined = `${title} ${body}`.toLowerCase();
    if (!OTP_CODE_REGEX.test(combined)) return false;
    return OTP_KEYWORDS.some((kw) => combined.includes(kw));
}

function shouldForwardNotification(
    item: { package_name: string; title: string; body: string },
    allowlistPackages: string[],
): boolean {
    if (!Array.isArray(allowlistPackages) || allowlistPackages.length === 0) return false;
    const pkg = (item.package_name || '').trim();
    if (!pkg || pkg.startsWith('com.aegis') || pkg.startsWith('io.aegis')) return false;
    if (!allowlistPackages.includes(pkg)) return false;
    if (isOtpOrSensitive2FA(item.title || '', item.body || '')) return false;
    return true;
}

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
