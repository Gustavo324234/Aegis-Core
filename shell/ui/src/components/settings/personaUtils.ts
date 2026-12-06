export interface PersonaData {
    prompt: string;
    name: string;
}

export interface GlobalProviderEntry {
    key_id: string;
    provider: string;
    label?: string;
    is_active: boolean;
    is_free_tier: boolean;
    rate_limited_until?: string;
    active_models?: string[];
}

export const NAME_PREFIX = 'Tu nombre es ';

export function parsePersonaString(raw: string): PersonaData {
    const start = raw.indexOf(NAME_PREFIX);
    if (start === -1) return { name: '', prompt: raw };
    const after = raw.slice(start + NAME_PREFIX.length);
    const dotIdx = after.indexOf('.');
    if (dotIdx === -1) return { name: after.trim(), prompt: '' };
    const name = after.slice(0, dotIdx).trim();
    const prompt = after.slice(dotIdx + 1).trim();
    return { name, prompt };
}

export function composePersonaString(data: PersonaData): string {
    const n = data.name.trim();
    const p = data.prompt.trim();
    if (!n) return p;
    return p ? `${NAME_PREFIX}${n}. ${p}` : `${NAME_PREFIX}${n}.`;
}

export const PERSONALITY_CHIPS = [
    {
        label: 'Cariñosa y sarcástica',
        prompt: 'Tenés una personalidad cariñosa, cercana y cómplice, pero con un toque de sarcasmo inteligente y humor sutil. Hablás en español rioplatense natural.',
    },
    {
        label: 'Profesional y preciso',
        prompt: 'Sos un asistente ejecutivo, analítico, preciso y estructurado. Priorizás respuestas claras, accionables y bien fundamentadas.',
    },
    {
        label: 'Casual y amigable',
        prompt: 'Sos un asistente cálido, relajado y empático. Explicás todo de forma simple y conversacional, como un buen amigo.',
    },
    {
        label: 'Directo y sin rodeos',
        prompt: 'Sos ultra conciso y vas directo al grano sin introducciones innecesarias. Priorizás velocidad y brevedad.',
    },
    {
        label: 'Curioso y creativo',
        prompt: 'Tenés un enfoque creativo, entusiasta y explorador. Proponés ideas originales y miradas alternativas.',
    },
];

