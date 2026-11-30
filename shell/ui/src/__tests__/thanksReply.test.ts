import { describe, expect, it } from 'vitest';
import { isPureThanks } from '../utils/thanksReply';

describe('isPureThanks (atajo local sin tokens)', () => {
    const shortCircuits = [
        'gracias',
        'Gracias!',
        'muchas gracias',
        'muchísimas gracias :)',
        'mil gracias!!!',
        'gracias por todo',
        'gracias por tu ayuda',
        'gracias por la info',
        'GRACIAS 🙏',
        'thanks',
        'Thank you!',
        'thanks a lot',
        'thank you very much',
        'thx',
        'cheers 😄',
    ];

    const normalFlow = [
        'gracias, hace tal cosa',
        'gracias, enviá el resumen por WhatsApp',
        'gracias por ayudarme con el informe de neones',
        'muchas gracias pero necesito algo más',
        'gracias! ¿podés recordarme mañana?',
        'thanks, please do that',
        'gracias por nada',
        'hola',
        '',
    ];

    it.each(shortCircuits)('responde localmente para %j', (text) => {
        expect(isPureThanks(text)).toBe(true);
    });

    it.each(normalFlow)('mantiene el flujo normal para %j', (text) => {
        expect(isPureThanks(text)).toBe(false);
    });
});
