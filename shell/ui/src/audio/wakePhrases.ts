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

export interface FuzzyWakeMatch {
    matched: boolean;
    wakeOnly: boolean;
    command: string;
}

const WAKE_CUE_WORDS = new Set(['escuchame', 'escucha', 'atendeme', 'decime']);

function foldWord(raw: string): string {
    return raw
        .toLowerCase()
        .normalize('NFD')
        .replace(/[\u0300-\u036f]/g, '')
        .replace(/[^a-z0-9]/g, '');
}

function spanishPhoneticSkeleton(word: string): string {
    let s = foldWord(word).replace(/v/g, 'b');
    if (s.startsWith('ll')) {
        s = 'y' + s.slice(2);
    } else if (s.startsWith('ch') || s.startsWith('sh')) {
        s = 'y' + s.slice(2);
    } else if (s.startsWith('j') || s.startsWith('h') || s.startsWith('g')) {
        s = 'y' + s.slice(1);
    }
    return s;
}

function levenshtein(a: string, b: string): number {
    if (a === b) return 0;
    if (!a.length) return b.length;
    if (!b.length) return a.length;
    const prev = Array.from({ length: b.length + 1 }, (_, i) => i);
    const curr = new Array<number>(b.length + 1);
    for (let i = 1; i <= a.length; i++) {
        curr[0] = i;
        for (let j = 1; j <= b.length; j++) {
            const cost = a[i - 1] === b[j - 1] ? 0 : 1;
            curr[j] = Math.min(curr[j - 1] + 1, prev[j] + 1, prev[j - 1] + cost);
        }
        for (let j = 0; j <= b.length; j++) prev[j] = curr[j];
    }
    return prev[b.length];
}

function matchesWakeToken(spoken: string, targets: string[]): boolean {
    if (!spoken) return false;
    const spokenSkel = spanishPhoneticSkeleton(spoken);
    for (const target of targets) {
        if (spoken === target) return true;
        const targetSkel = spanishPhoneticSkeleton(target);
        if (spokenSkel === targetSkel) return true;
        if (target.length >= 5 && Math.abs(spoken.length - target.length) <= 1) {
            if (levenshtein(spoken, target) <= 1 || levenshtein(spokenSkel, targetSkel) <= 1) {
                return true;
            }
        }
    }
    return false;
}

/**
 * Recovers wake-word calls over background music when Whisper transcribes
 * phonetic variants (e.g. "Yarvis", "Charvis", "Jarbis") or prepends 1–4 words
 * of ambient song lyrics before the assistant's name.
 */
export function matchFuzzyWakeTranscript(
    transcript: string,
    agentName: string,
    customWakePhrase?: string | null,
): FuzzyWakeMatch {
    const trimmed = transcript.trim();
    if (!trimmed) return { matched: false, wakeOnly: false, command: '' };

    const words: Array<{ start: number; end: number; norm: string }> = [];
    const re = /[\p{L}\p{N}]+/gu;
    let m: RegExpExecArray | null;
    while ((m = re.exec(trimmed)) !== null) {
        const norm = foldWord(m[0]);
        if (norm) {
            words.push({ start: m.index, end: m.index + m[0].length, norm });
        }
    }
    if (words.length === 0) return { matched: false, wakeOnly: false, command: '' };

    const customTokens = (customWakePhrase || '')
        .split(/\s+/)
        .map(foldWord)
        .filter(Boolean);

    const targets = new Set<string>(['aegis', 'eyis', 'egis', 'ayis', 'hegis', 'ejis']);
    const nameFolded = foldWord(agentName);
    if (nameFolded) targets.add(nameFolded);
    if (nameFolded === 'jarvis') {
        for (const v of ['yarvis', 'charvis', 'sharvis', 'jarbis', 'yarbis', 'harvis', 'garvis', 'arvis', 'llarvis']) {
            targets.add(v);
        }
    }
    const targetList = Array.from(targets);

    let matchedEndIdx = -1;
    const maxScanStart = Math.max(0, words.length - 12);

    if (customTokens.length > 0) {
        for (let s = maxScanStart; s + customTokens.length <= words.length; s++) {
            const ok = customTokens.every((tok, offset) => {
                const w = words[s + offset].norm;
                return w === tok || (tok === 'aegis' ? matchesWakeToken(w, ['aegis', 'eyis', 'egis', 'ayis', 'hegis', 'ejis']) : matchesWakeToken(w, [tok]));
            });
            if (ok) {
                matchedEndIdx = s + customTokens.length - 1;
                break;
            }
        }
    }

    if (matchedEndIdx < 0) {
        for (let i = maxScanStart; i < words.length; i++) {
            if (matchesWakeToken(words[i].norm, targetList)) {
                matchedEndIdx = i;
                break;
            }
        }
    }

    if (matchedEndIdx < 0) {
        return { matched: false, wakeOnly: false, command: '' };
    }

    let endIdx = matchedEndIdx;
    if (endIdx + 1 < words.length && WAKE_CUE_WORDS.has(words[endIdx + 1].norm)) {
        endIdx += 1;
    }
    if (endIdx + 2 < words.length && words[endIdx + 1].norm === 'por' && words[endIdx + 2].norm === 'favor') {
        endIdx += 2;
    }

    const tail = trimmed
        .slice(words[endIdx].end)
        .replace(/^[,.:;!?¿¡\-—\s]+/, '')
        .trim();

    return {
        matched: true,
        wakeOnly: tail.length === 0,
        command: tail,
    };
}
