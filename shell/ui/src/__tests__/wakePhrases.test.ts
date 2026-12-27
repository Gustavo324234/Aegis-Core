import { describe, expect, it } from 'vitest';
import {
    detectPersonaTone,
    isFarewellUtterance,
    matchFuzzyWakeTranscript,
    pickWakeFarewell,
    pickWakeGreeting,
} from '../audio/wakePhrases';

describe('wakePhrases', () => {
    it('detects cordial, direct, and warm tones from persona prompts', () => {
        expect(detectPersonaTone('Sos un asistente cordial y profesional.')).toBe('cordial');
        expect(detectPersonaTone('Sos ultra conciso y vas directo al grano.')).toBe('direct');
        expect(detectPersonaTone('Sos un asistente cálido y amigable.')).toBe('warm');
    });

    it('adapts cordial greetings to user gender and avoids immediate repeats', () => {
        const male1 = pickWakeGreeting('male', 'cordial');
        const male2 = pickWakeGreeting('male', 'cordial');
        expect(male1.toLowerCase()).toContain('señor');
        expect(male2.toLowerCase()).toContain('señor');
        expect(male2).not.toBe(male1);

        const female1 = pickWakeGreeting('female', 'cordial');
        const female2 = pickWakeGreeting('female', 'cordial');
        expect(female1.toLowerCase()).toContain('señora');
        expect(female2.toLowerCase()).toContain('señora');
        expect(female2).not.toBe(female1);
    });

    it('adapts cordial farewells to user gender and avoids immediate repeats', () => {
        const f1 = pickWakeFarewell('male', 'cordial');
        const f2 = pickWakeFarewell('male', 'cordial');
        expect(f1.toLowerCase()).toContain('señor');
        expect(f2).not.toBe(f1);

        const ff1 = pickWakeFarewell('female', 'cordial');
        expect(ff1.toLowerCase()).toContain('señora');
    });

    it('matches pure gratitude/closing phrases and ignores real commands', () => {
        expect(isFarewellUtterance('Gracias')).toBe(true);
        expect(isFarewellUtterance('¡Muchas gracias, Aegis!')).toBe(true);
        expect(isFarewellUtterance('listo gracias')).toBe(true);
        expect(isFarewellUtterance('eso es todo')).toBe(true);
        expect(isFarewellUtterance('chau')).toBe(true);

        expect(isFarewellUtterance('¿Qué hora es?')).toBe(false);
        expect(isFarewellUtterance('Gracias, ¿podés decirme el clima?')).toBe(false);
    });

    it('matches phonetic variants and mid-sentence wake words over background music', () => {
        expect(matchFuzzyWakeTranscript('Yarvis', 'Jarvis')).toEqual({
            matched: true,
            wakeOnly: true,
            command: '',
        });
        expect(matchFuzzyWakeTranscript('Charvis poné Las Pastillas', 'Jarvis')).toEqual({
            matched: true,
            wakeOnly: false,
            command: 'poné Las Pastillas',
        });
        expect(matchFuzzyWakeTranscript('de música ligera Jarvis', 'Jarvis')).toEqual({
            matched: true,
            wakeOnly: true,
            command: '',
        });
        expect(matchFuzzyWakeTranscript('Jarbis escuchame, qué hora es', 'Jarvis')).toEqual({
            matched: true,
            wakeOnly: false,
            command: 'qué hora es',
        });
        expect(matchFuzzyWakeTranscript('hola marcos cómo estás', 'Jarvis')).toEqual({
            matched: false,
            wakeOnly: false,
            command: '',
        });
    });
});
