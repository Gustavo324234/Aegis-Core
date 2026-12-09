import type { UserGender } from './naturalVoice';

export type PersonaTone = 'cordial' | 'warm' | 'direct';

const GREETING_POOLS: Record<PersonaTone, Record<UserGender, string[]>> = {
    cordial: {
        male: [
            '¡Sí, señor!',
            '¿En qué le puedo ayudar, señor?',
            'A sus órdenes, señor.',
            'Dígame, señor.',
            'Lo escucho, señor.',
        ],
        female: [
            '¡Sí, señora!',
            '¿En qué le puedo ayudar, señora?',
            'A sus órdenes, señora.',
            'Dígame, señora.',
            'La escucho, señora.',
        ],
        neutral: [
            '¡Sí! ¿En qué le puedo ayudar?',
            'A sus órdenes.',
            'Dígame, lo escucho.',
            '¿Qué necesita?',
            'Aquí estoy, dígame.',
        ],
    },
    warm: {
        male: [
            '¡Sí! ¿Qué necesitás?',
            '¡Acá estoy! Decime.',
            '¿En qué te doy una mano?',
            'Te escucho, decime.',
            '¡Hola! ¿Qué hacemos hoy?',
        ],
        female: [
            '¡Sí! ¿Qué necesitás?',
            '¡Acá estoy! Decime.',
            '¿En qué te doy una mano?',
            'Te escucho, decime.',
            '¡Hola! ¿Qué hacemos hoy?',
        ],
        neutral: [
            '¡Sí! ¿Qué necesitás?',
            '¡Acá estoy! Decime.',
            '¿En qué te ayudo?',
            'Te escucho.',
            '¿Qué tal? Decime.',
        ],
    },
    direct: {
        male: [
            '¡Sí, señor! Decime.',
            'Te escucho.',
            '¿Qué necesitás?',
            'Adelante, señor.',
            'Listo, te escucho.',
        ],
        female: [
            '¡Sí, señora! Decime.',
            'Te escucho.',
            '¿Qué necesitás?',
            'Adelante, señora.',
            'Listo, te escucho.',
        ],
        neutral: [
            '¡Sí! Decime.',
            'Te escucho.',
            '¿Qué necesitás?',
            'Adelante.',
            'Listo, te escucho.',
        ],
    },
};

const FAREWELL_POOLS: Record<PersonaTone, Record<UserGender, string[]>> = {
    cordial: {
        male: [
            '¡De nada, señor!',
            'Un placer ayudarle, señor.',
            'Para servirle, señor.',
            'Cuando guste, señor.',
            'A su disposición, señor.',
        ],
        female: [
            '¡De nada, señora!',
            'Un placer ayudarle, señora.',
            'Para servirle, señora.',
            'Cuando guste, señora.',
            'A su disposición, señora.',
        ],
        neutral: [
            '¡De nada!',
            'Un placer ayudarle.',
            'Para servirle.',
            'Cuando guste.',
            'A su disposición.',
        ],
    },
    warm: {
        male: [
            '¡De nada!',
            '¡Un placer!',
            '¡Cuando quieras!',
            '¡Para eso estoy!',
            '¡Nos vemos! Avisame si necesitás algo más.',
        ],
        female: [
            '¡De nada!',
            '¡Un placer!',
            '¡Cuando quieras!',
            '¡Para eso estoy!',
            '¡Nos vemos! Avisame si necesitás algo más.',
        ],
        neutral: [
            '¡De nada!',
            '¡Un placer!',
            '¡Cuando quieras!',
            '¡Para eso estoy!',
            'Avisame cuando necesites algo más.',
        ],
    },
    direct: {
        male: [
            '¡De nada, señor!',
            'Listo, señor.',
            'Un placer.',
            'Cuando quieras.',
        ],
        female: [
            '¡De nada, señora!',
            'Listo, señora.',
            'Un placer.',
            'Cuando quieras.',
        ],
        neutral: [
            '¡De nada!',
            'Listo.',
            'Un placer.',
            'Cuando quieras.',
        ],
    },
};

let lastGreeting = '';
let lastFarewell = '';

/**
 * Infers the interaction tone from the saved persona prompt.
 */
export function detectPersonaTone(personaPrompt: string): PersonaTone {
    const folded = personaPrompt
        .toLowerCase()
        .normalize('NFD')
        .replace(/[\u0300-\u036f]/g, '');

    if (/(cordial|formal|respetuos|ejecutiv|caballero|senor|profesional|preciso|cortes)/.test(folded)) {
        return 'cordial';
    }
    if (/(directo|conciso|sin rodeos|breve)/.test(folded)) {
        return 'direct';
    }
    return 'warm';
}

function pickNonRepeating(pool: string[], lastValue: string): string {
    if (pool.length === 0) return '';
    if (pool.length === 1) return pool[0];
    const candidates = pool.filter((item) => item !== lastValue);
    const chosen = candidates[Math.floor(Math.random() * candidates.length)] ?? pool[0];
    return chosen;
}

/**
 * Returns a preloaded zero-token greeting adapted to user gender and persona tone.
 */
export function pickWakeGreeting(userGender: UserGender = 'neutral', tone: PersonaTone = 'cordial'): string {
    const pool = GREETING_POOLS[tone]?.[userGender] ?? GREETING_POOLS.cordial.neutral;
    lastGreeting = pickNonRepeating(pool, lastGreeting);
    return lastGreeting;
}

/**
 * Returns a preloaded zero-token farewell adapted to user gender and persona tone.
 */
export function pickWakeFarewell(userGender: UserGender = 'neutral', tone: PersonaTone = 'cordial'): string {
    const pool = FAREWELL_POOLS[tone]?.[userGender] ?? FAREWELL_POOLS.cordial.neutral;
    lastFarewell = pickNonRepeating(pool, lastFarewell);
    return lastFarewell;
}

const FAREWELL_EXACT_SET = new Set([
    'gracias',
    'muchas gracias',
    'mil gracias',
    'muchisimas gracias',
    'te agradezco',
    'ok gracias',
    'dale gracias',
    'bueno gracias',
    'perfecto gracias',
    'genial gracias',
    'listo gracias',
    'vale gracias',
    'listo',
    'eso es todo',
    'nada mas',
    'ya esta',
    'por ahora nada mas',
    'chau',
    'chao',
    'adios',
    'hasta luego',
    'nos vemos',
    'thanks',
    'thank you',
    'thank you very much',
    'bye',
    'goodbye',
]);

/**
 * Returns true if the utterance is a pure gratitude or closing phrase
 * that should end the follow-up conversation without invoking the LLM.
 */
export function isFarewellUtterance(text: string): boolean {
    const normalized = text
        .toLowerCase()
        .normalize('NFD')
        .replace(/[\u0300-\u036f]/g, '')
        .replace(/[^\w\s]/g, ' ')
        .replace(/\s+/g, ' ')
        .trim();

    if (!normalized) return false;
    if (FAREWELL_EXACT_SET.has(normalized)) return true;

    // Strip optional trailing agent name or polite filler (e.g. "gracias aegis", "muchas gracias por todo")
    const withoutTail = normalized
        .replace(/\b(por todo|amigo|amiga|aegis|senor|senora)\b/g, '')
        .replace(/\s+/g, ' ')
        .trim();

    return FAREWELL_EXACT_SET.has(withoutTail);
}
