/** Respuestas puramente sociales: se generan en la UI, sin llamar al router (0 tokens). */
export const THANKS_REPLIES_ES = ['De nada 😊', 'Con gusto', 'No hay de qué', 'Encantado de ayudarte'];
export const THANKS_REPLIES_EN = ["You're welcome 😊", 'Happy to help', 'No problem', 'Anytime'];

/**
 * Detecta agradecimientos sueltos (con signos, emoji o intensificadores), pero NO
 * "gracias, hacé tal cosa": cualquier contenido adicional vuelve al flujo normal.
 */
export function isPureThanks(raw: string): boolean {
    const normalized = raw
        .trim()
        .toLowerCase()
        .normalize('NFD')
        .replace(/[\u0300-\u036f]/g, '')
        .replace(/[^\p{L}\p{N}\s]/gu, ' ')
        .replace(/\s+/g, ' ')
        .trim();
    if (!normalized) return false;
    const es = /^(?:(?:muchas|muchisimas|muy|mil|un monton de|un millon de)\s+)*gracias(?:\s+por\s+(?:todo|todos|tu ayuda|la ayuda|la info|la informacion|el dato|los datos|ayudarme|avisarme|eso|ello|venir|contestar))?$/;
    const en = /^(?:thanks|thank you|thx|ty|cheers|many thanks|thanks a lot|thank you very much|thanks heaps|i appreciate it|appreciate it)$/;
    return es.test(normalized) || en.test(normalized);
}
