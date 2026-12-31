/**
 * naturalVoice.ts
 * Motor unificado y simplificado de Voz Natural (TTS + STT) y Personalización Visual (Avatar/Voz)
 * para Aegis Personal Assistant.
 * - Prioriza síntesis Neural TTS desde el backend (/api/siren/tts -> Edge Neural / ElevenLabs)
 *   para sonar natural en cualquier navegador sin requerir API keys.
 * - Respaldo automático offline mediante Web Speech API (`window.speechSynthesis`).
 * - Limpia Markdown, bloques de código, URLs y símbolos antes de hablar.
 */

export type VoiceGender = 'female' | 'male';

export interface NeuralVoiceOption {
    id: string;       // prefijo "neural:<voice_id>"
    voiceId: string;  // ID real Edge Neural, ej: "es-AR-ElenaNeural"
    name: string;
    label: string;
    gender: VoiceGender;
    lang: string;
    region: string;
}

export const NEURAL_VOICES: NeuralVoiceOption[] = [
    { id: 'neural:es-AR-ElenaNeural', voiceId: 'es-AR-ElenaNeural', name: 'Elena', label: 'Elena (Neural · Argentina)', gender: 'female', lang: 'es-AR', region: 'Argentina' },
    { id: 'neural:es-AR-TomasNeural', voiceId: 'es-AR-TomasNeural', name: 'Tomás', label: 'Tomás (Neural · Argentina)', gender: 'male', lang: 'es-AR', region: 'Argentina' },
    { id: 'neural:es-MX-DaliaNeural', voiceId: 'es-MX-DaliaNeural', name: 'Dalia', label: 'Dalia (Neural · México)', gender: 'female', lang: 'es-MX', region: 'México' },
    { id: 'neural:es-MX-JorgeNeural', voiceId: 'es-MX-JorgeNeural', name: 'Jorge', label: 'Jorge (Neural · México)', gender: 'male', lang: 'es-MX', region: 'México' },
    { id: 'neural:es-ES-ElviraNeural', voiceId: 'es-ES-ElviraNeural', name: 'Elvira', label: 'Elvira (Neural · España)', gender: 'female', lang: 'es-ES', region: 'España' },
    { id: 'neural:es-ES-AlvaroNeural', voiceId: 'es-ES-AlvaroNeural', name: 'Álvaro', label: 'Álvaro (Neural · España)', gender: 'male', lang: 'es-ES', region: 'España' },
    { id: 'neural:es-CO-SalomeNeural', voiceId: 'es-CO-SalomeNeural', name: 'Salomé', label: 'Salomé (Neural · Colombia)', gender: 'female', lang: 'es-CO', region: 'Colombia' },
    { id: 'neural:es-US-PalomaNeural', voiceId: 'es-US-PalomaNeural', name: 'Paloma', label: 'Paloma (Neural · Latam)', gender: 'female', lang: 'es-US', region: 'Latam' },
    { id: 'neural:es-US-AlonsoNeural', voiceId: 'es-US-AlonsoNeural', name: 'Alonso', label: 'Alonso (Neural · Latam)', gender: 'male', lang: 'es-US', region: 'Latam' },
    { id: 'neural:en-US-AvaMultilingualNeural', voiceId: 'en-US-AvaMultilingualNeural', name: 'Ava', label: 'Ava (Neural · English)', gender: 'female', lang: 'en-US', region: 'Multilingual' },
    { id: 'neural:en-US-AndrewMultilingualNeural', voiceId: 'en-US-AndrewMultilingualNeural', name: 'Andrew', label: 'Andrew (Neural · English)', gender: 'male', lang: 'en-US', region: 'Multilingual' },
    { id: 'neural:en-US-EmmaMultilingualNeural', voiceId: 'en-US-EmmaMultilingualNeural', name: 'Emma', label: 'Emma (Neural · English)', gender: 'female', lang: 'en-US', region: 'Multilingual' },
    { id: 'neural:en-GB-SoniaNeural', voiceId: 'en-GB-SoniaNeural', name: 'Sonia', label: 'Sonia (Neural · UK)', gender: 'female', lang: 'en-GB', region: 'UK' },
    { id: 'neural:en-GB-RyanNeural', voiceId: 'en-GB-RyanNeural', name: 'Ryan', label: 'Ryan (Neural · UK)', gender: 'male', lang: 'en-GB', region: 'UK' },
];

type TtsAuthProvider = () => { tenantId: string | null; sessionKey: string | null };
let ttsAuthProvider: TtsAuthProvider | null = null;

export function setTtsAuthProvider(provider: TtsAuthProvider): void {
    ttsAuthProvider = provider;
}

export type UserGender = 'male' | 'female' | 'neutral';

export interface VoicePrefs {
    voiceURI: string;          // '' = selección automática inteligente según género e idioma
    voiceGender: VoiceGender;  // 'female' | 'male'
    userGender?: UserGender;   // 'male' | 'female' | 'neutral' (trato al usuario)
    personaTone?: 'cordial' | 'warm' | 'direct'; // Tono inferido de la personalidad
    voicePreset: string;       // 'female-warm' | 'female-dynamic' | 'male-natural' | 'male-deep' | 'custom'
    rate: number;              // default 1.02
    pitch: number;             // default 1.0
    lang: string;              // default 'es-AR'
    autoContinueMic: boolean;  // Modo conversación manos libres
    silenceHangoverMs: number; // Tolerancia a pausas / respiración (ms)
    followupWindowSecs: number; // Segundos tras respuesta sin repetir wake-word
    avatarId: string;          // 'sol-amber' | 'orb-cyan' | 'nova-purple' | 'atlas-emerald' | 'crimson-flame' | 'minimal-bot' | 'custom'
    customAvatarUrl: string;   // Data URL si el usuario subió su propia imagen
}

export interface VoiceStylePreset {
    id: string;
    label: string;
    desc: string;
    gender: VoiceGender;
    rate: number;
    pitch: number;
}

export const VOICE_STYLE_PRESETS: VoiceStylePreset[] = [
    {
        id: 'female-warm',
        label: 'Femenina Cálida',
        desc: 'Tono cercano, fluido y natural',
        gender: 'female',
        rate: 1.02,
        pitch: 1.0,
    },
    {
        id: 'female-dynamic',
        label: 'Femenina Dinámica',
        desc: 'Ágil, expresiva y enérgica',
        gender: 'female',
        rate: 1.12,
        pitch: 1.05,
    },
    {
        id: 'male-natural',
        label: 'Masculina Serena',
        desc: 'Voz masculina clara y equilibrada',
        gender: 'male',
        rate: 1.0,
        pitch: 0.95,
    },
    {
        id: 'male-deep',
        label: 'Masculina Profunda',
        desc: 'Tono grave, calmo y ejecutivo',
        gender: 'male',
        rate: 0.96,
        pitch: 0.85,
    },
];

const PREFS_STORAGE_KEY = 'aegis_natural_voice_prefs';

const DEFAULT_PREFS: VoicePrefs = {
    voiceURI: '',
    voiceGender: 'female',
    userGender: 'neutral',
    voicePreset: 'female-warm',
    rate: 1.02,
    pitch: 1.0,
    lang: 'es-AR',
    autoContinueMic: false,
    silenceHangoverMs: 2400,
    followupWindowSecs: 8,
    avatarId: 'orb-cyan',
    customAvatarUrl: '',
};

export function loadVoicePrefs(): VoicePrefs {
    try {
        const raw = localStorage.getItem(PREFS_STORAGE_KEY);
        if (!raw) return { ...DEFAULT_PREFS };
        return { ...DEFAULT_PREFS, ...JSON.parse(raw) };
    } catch {
        return { ...DEFAULT_PREFS };
    }
}

export function saveVoicePrefs(prefs: Partial<VoicePrefs>): VoicePrefs {
    const merged = { ...loadVoicePrefs(), ...prefs };
    try {
        localStorage.setItem(PREFS_STORAGE_KEY, JSON.stringify(merged));
        if (typeof window !== 'undefined') {
            window.dispatchEvent(new CustomEvent('aegis-voice-prefs-changed', { detail: merged }));
        }
    } catch {
        /* ignore */
    }
    return merged;
}

const MALE_VOICE_PATTERNS = /\b(tomas|tomás|alvaro|álvaro|jorge|alonso|gonzalo|lorenzo|emilio|dario|darío|pablo|raul|raúl|carlos|diego|juan|andres|andrés|mateo|marcelo|federico|nicolas|nicolás|alejandro|rodrigo|manuel|javier|miguel|fernando|male|hombre|masculin|guy|christopher|eric|brian|andrew|david|mark|daniel|george|james|richard|roger|steffan|rishi|aaron|reed|rocko|eddy)\b/i;

const FEMALE_VOICE_PATTERNS = /\b(elena|dalia|elvira|paloma|salome|salomé|catalina|sabina|helena|laura|paulina|monica|mónica|luciana|sofia|sofía|camila|valeria|andrea|ximena|beatriz|renata|carmen|paola|gabriela|clara|belen|belén|female|mujer|femenin|aria|jenny|michelle|sonia|zira|hazel|samantha|victoria|karen|ava|emma|flo|sandy|shelley)\b/i;

export function detectVoiceGender(v: SpeechSynthesisVoice): 'female' | 'male' | 'neutral' {
    const name = v.name.toLowerCase();
    if (MALE_VOICE_PATTERNS.test(name)) return 'male';
    if (FEMALE_VOICE_PATTERNS.test(name)) return 'female';
    return 'neutral';
}

/**
 * Limpia Markdown, código, URLs y símbolos para que la síntesis de voz
 * lea el texto con fluidez humana en lugar de deletrear asteriscos o símbolos.
 */
export function cleanMarkdownForSpeech(raw: string): string {
    if (!raw) return '';
    return raw
        .replace(/\[(?:AEGIS_[A-Z0-9_]+|MUSIC_[A-Z0-9_]+|VIDEO_[A-Z0-9_]+|CONTEXT)(?::[^\]]*)?\]/gi, ' ')
        .replace(/```[\s\S]*?```/g, ' ')
        .replace(/`([^`]+)`/g, '$1')
        .replace(/!\[[^\]]*\]\([^)]+\)/g, '')
        .replace(/\[([^\]]+)\]\([^)]+\)/g, '$1')
        .replace(/https?:\/\/\S+/g, '')
        .replace(/^#{1,6}\s+/gm, '')
        .replace(/\*\*([^*]+)\*\*/g, '$1')
        .replace(/\*([^*]+)\*/g, '$1')
        .replace(/__([^_]+)__/g, '$1')
        .replace(/_([^_]+)_/g, '$1')
        .replace(/~~([^~]+)~~/g, '$1')
        .replace(/^\s*[-*•·]\s+/gm, ', ')
        .replace(/---+|\*\*\*+/g, ' ')
        .replace(/[\u{1F300}-\u{1FAFF}\u{2600}-\u{27BF}]/gu, '')
        .replace(/\n+/g, '. ')
        .replace(/\s{2,}/g, ' ')
        .replace(/\.\s*\./g, '.')
        .trim();
}

/**
 * Puntúa qué tan natural es una voz del navegador para priorizar voces Neurales/Cloud
 * sobre las voces robóticas locales (SAPI5 Desktop), respetando el género preferido.
 */
export function scoreVoiceNaturalness(
    v: SpeechSynthesisVoice,
    preferredLang: string = 'es',
    preferredGender?: VoiceGender,
): number {
    const langLower = v.lang.toLowerCase();
    const nameLower = v.name.toLowerCase();
    const targetPrefix = preferredLang.slice(0, 2).toLowerCase();

    if (!langLower.startsWith(targetPrefix)) {
        return -100;
    }

    let score = 10;

    // 1. Voces Neurales / Natural Online de Microsoft Edge (las más humanas del mercado gratis)
    if (nameLower.includes('natural') || nameLower.includes('online')) {
        score += 100;
    }

    // 2. Voces Cloud de Google Chrome ("Google español", "Google español de Estados Unidos")
    if (nameLower.includes('google')) {
        score += 80;
    }

    // 3. Voces Premium/Enhanced de macOS/iOS
    if (nameLower.includes('premium') || nameLower.includes('enhanced') || nameLower.includes('siri')) {
        score += 75;
    }
    if (nameLower.includes('paulina') || nameLower.includes('mónica') || nameLower.includes('monica') || nameLower.includes('luciana') || nameLower.includes('jorge') || nameLower.includes('juan') || nameLower.includes('diego')) {
        score += 35;
    }

    // 4. Preferencia regional rioplatense / latinoamericana
    if (langLower === 'es-ar' || nameLower.includes('elena') || nameLower.includes('tomas') || nameLower.includes('tomás')) {
        score += 25;
    } else if (langLower === 'es-mx' || langLower === 'es-us' || langLower === 'es-419' || nameLower.includes('dalia') || nameLower.includes('jorge') || nameLower.includes('alonso') || nameLower.includes('paloma')) {
        score += 15;
    } else if (langLower.startsWith('es')) {
        score += 10;
    }

    // 5. Ajuste por género de voz elegido (Femenina vs Masculina)
    if (preferredGender) {
        const detected = detectVoiceGender(v);
        if (detected === preferredGender) {
            score += 90;
        } else if (detected !== 'neutral') {
            score -= 80;
        }
    }

    // 6. Penalizar fuertemente voces SAPI5 Desktop viejas ("Microsoft Sabina Desktop", "Helena Desktop")
    if (nameLower.includes('desktop')) {
        score -= 50;
    }
    if (v.localService && !nameLower.includes('natural') && !nameLower.includes('google')) {
        score -= 20;
    }

    return score;
}

export interface ScoredVoice {
    voice: SpeechSynthesisVoice;
    score: number;
    isNatural: boolean;
    gender: 'female' | 'male' | 'neutral';
    label: string;
}

export function getSortedVoices(langPrefix: string = 'es', preferredGender?: VoiceGender): SpeechSynthesisVoice[] {
    if (typeof window === 'undefined' || !window.speechSynthesis) return [];
    const all = window.speechSynthesis.getVoices();
    const matching = all.filter(v => v.lang.toLowerCase().startsWith(langPrefix.slice(0, 2).toLowerCase()));
    const pool = matching.length > 0 ? matching : all;
    return [...pool].sort(
        (a, b) => scoreVoiceNaturalness(b, langPrefix, preferredGender) - scoreVoiceNaturalness(a, langPrefix, preferredGender)
    );
}

export function getScoredVoices(langPrefix: string = 'es', preferredGender?: VoiceGender): ScoredVoice[] {
    return getSortedVoices(langPrefix, preferredGender).map((voice) => {
        const baseScore = scoreVoiceNaturalness(voice, langPrefix);
        const score = scoreVoiceNaturalness(voice, langPrefix, preferredGender);
        const isNatural = baseScore >= 50;
        const gender = detectVoiceGender(voice);
        const cleanName = voice.name
            .replace(/^Microsoft\s+/i, '')
            .replace(/\s+Online\s+\(Natural\)\s*-?\s*/i, ' (Neural) - ');
        return {
            voice,
            score,
            isNatural,
            gender,
            label: cleanName,
        };
    });
}

export function selectBestVoice(langPrefix: string = 'es'): SpeechSynthesisVoice | null {
    if (typeof window === 'undefined' || !window.speechSynthesis) return null;
    const prefs = loadVoicePrefs();
    const all = window.speechSynthesis.getVoices();
    if (all.length === 0) return null;

    if (prefs.voiceURI) {
        const cleanBrowserUri = prefs.voiceURI.startsWith('browser:')
            ? prefs.voiceURI.slice('browser:'.length)
            : prefs.voiceURI;
        const explicit = all.find(v => v.voiceURI === cleanBrowserUri || v.name === cleanBrowserUri);
        if (explicit) return explicit;
    }

    const sorted = getSortedVoices(langPrefix, prefs.voiceGender);
    return sorted[0] ?? null;
}

/**
 * Divide un texto largo en fragmentos por oración (máx `maxLen` caracteres).
 */
function splitIntoNaturalChunks(text: string, maxLen: number = 180): string[] {
    const rawSentences = text
        .split(/(?<=[.!?¡¿…])\s+/)
        .map(s => s.trim())
        .filter(Boolean);

    const chunks: string[] = [];
    for (const sentence of rawSentences) {
        if (sentence.length <= maxLen) {
            chunks.push(sentence);
        } else {
            const subParts = sentence.split(/(?<=[,;:])\s+/);
            let current = '';
            for (const part of subParts) {
                if ((current + ' ' + part).trim().length <= maxLen) {
                    current = (current + ' ' + part).trim();
                } else {
                    if (current) chunks.push(current);
                    current = part.trim();
                }
            }
            if (current) chunks.push(current);
        }
    }
    return chunks.length > 0 ? chunks : [text];
}

export function detectLanguage(text: string): string {
    const spanishChars = /[áéíóúñÁÉÍÓÚÑ¿¡]/;
    const commonSpanish = /\b(el|la|los|las|un|una|en|es|y|o|pero|por|para|con|que|como|cómo|hola|soy|puedo|ayudar)\b/i;
    return spanishChars.test(text) || commonSpanish.test(text) ? 'es-AR' : 'en-US';
}

let activePlaybackToken = 0;
let neuralSpeaking = false;
let activeAudio: HTMLAudioElement | null = null;
let activeAbort: AbortController | null = null;
let activeObjectUrl: string | null = null;

function cleanupNeuralPlayback(): void {
    neuralSpeaking = false;
    if (activeAbort) {
        try {
            activeAbort.abort();
        } catch {
            /* ignore */
        }
        activeAbort = null;
    }
    if (activeAudio) {
        try {
            activeAudio.pause();
            activeAudio.removeAttribute('src');
            activeAudio.load();
        } catch {
            /* ignore */
        }
        activeAudio = null;
    }
    if (activeObjectUrl && typeof URL !== 'undefined' && typeof URL.revokeObjectURL === 'function') {
        try {
            URL.revokeObjectURL(activeObjectUrl);
        } catch {
            /* ignore */
        }
        activeObjectUrl = null;
    }
}

export function isSpeakingNow(): boolean {
    return neuralSpeaking || (typeof window !== 'undefined' && Boolean(window.speechSynthesis?.speaking));
}

export function stopSpeaking(): void {
    activePlaybackToken++;
    cleanupNeuralPlayback();
    if (typeof window !== 'undefined' && window.speechSynthesis) {
        try {
            window.speechSynthesis.cancel();
        } catch {
            /* ignore */
        }
    }
}

function speakWithBrowserSpeechSynthesis(
    clean: string,
    token: number,
    onDone?: () => void,
): void {
    if (typeof window === 'undefined' || !window.speechSynthesis) {
        if (token === activePlaybackToken) onDone?.();
        return;
    }

    const prefs = loadVoicePrefs();
    const detectedLang = detectLanguage(clean);
    const langPrefix = detectedLang.slice(0, 2);
    const bestVoice = selectBestVoice(langPrefix);

    // Si el usuario pidió voz masculina pero el navegador solo tiene una voz neutra/femenina
    // (como "Google español" en Chrome sin voces adicionales instaladas), bajamos sutilmente el pitch
    // para darle un timbre más masculino.
    let effectivePitch = prefs.pitch;
    if (prefs.voiceGender === 'male' && bestVoice && detectVoiceGender(bestVoice) !== 'male') {
        effectivePitch = Math.min(prefs.pitch, 0.80);
    }

    const chunks = splitIntoNaturalChunks(clean, 180);
    let currentIdx = 0;
    let finished = false;

    const finishOnce = () => {
        if (finished) return;
        finished = true;
        if (token === activePlaybackToken) {
            onDone?.();
        }
    };

    const wordCount = clean.split(/\s+/).length;
    const safetyMs = Math.min(90_000, Math.max(8_000, (wordCount / 2.2) * 1000 + 6_000));
    const safetyTimer = setTimeout(finishOnce, safetyMs);

    const speakNextChunk = () => {
        if (token !== activePlaybackToken) {
            clearTimeout(safetyTimer);
            return;
        }
        if (currentIdx >= chunks.length) {
            clearTimeout(safetyTimer);
            finishOnce();
            return;
        }

        const chunkText = chunks[currentIdx++];
        const utterance = new SpeechSynthesisUtterance(chunkText);

        if (bestVoice) {
            utterance.voice = bestVoice;
            utterance.lang = bestVoice.lang;
        } else {
            utterance.lang = prefs.lang || detectedLang;
        }

        utterance.rate = prefs.rate;
        utterance.pitch = effectivePitch;

        utterance.onend = () => {
            speakNextChunk();
        };
        utterance.onerror = () => {
            speakNextChunk();
        };

        window.speechSynthesis.speak(utterance);
    };

    if (window.speechSynthesis.getVoices().length === 0) {
        const handleVoicesLoaded = () => {
            window.speechSynthesis.removeEventListener('voiceschanged', handleVoicesLoaded);
            speakNextChunk();
        };
        window.speechSynthesis.addEventListener('voiceschanged', handleVoicesLoaded);
        setTimeout(() => {
            window.speechSynthesis.removeEventListener('voiceschanged', handleVoicesLoaded);
            if (currentIdx === 0 && token === activePlaybackToken) {
                speakNextChunk();
            }
        }, 400);
    } else {
        speakNextChunk();
    }
}

async function fetchNeuralTtsBlob(
    chunkText: string,
    auth: { tenantId: string; sessionKey: string },
    prefs: VoicePrefs,
    detectedLang: string,
    signal: AbortSignal,
): Promise<Blob> {
    const res = await fetch('/api/siren/tts', {
        method: 'POST',
        signal,
        headers: {
            'Content-Type': 'application/json',
            'x-citadel-tenant': auth.tenantId,
            'x-citadel-key': auth.sessionKey,
        },
        body: JSON.stringify({
            text: chunkText,
            voice: prefs.voiceURI.startsWith('neural:') ? prefs.voiceURI : undefined,
            gender: prefs.voiceGender,
            lang: detectedLang,
            rate: prefs.rate,
            pitch: prefs.pitch,
        }),
    });
    if (!res.ok) {
        throw new Error(`Neural TTS HTTP ${res.status}`);
    }
    const blob = await res.blob();
    if (!blob || blob.size === 0) {
        throw new Error('Neural TTS returned empty audio');
    }
    return blob;
}

function playNeuralBlob(blob: Blob, token: number, signal: AbortSignal): Promise<void> {
    return new Promise((resolve, reject) => {
        if (token !== activePlaybackToken || signal.aborted) {
            resolve();
            return;
        }
        const url = URL.createObjectURL(blob);
        activeObjectUrl = url;
        const audio = new Audio(url);
        activeAudio = audio;

        let settled = false;
        const cleanup = () => {
            audio.onended = null;
            audio.onerror = null;
            signal.removeEventListener('abort', onAbort);
            clearTimeout(safetyTimer);
            if (activeAudio === audio) activeAudio = null;
            if (activeObjectUrl === url) {
                try {
                    URL.revokeObjectURL(url);
                } catch {
                    /* ignore */
                }
                activeObjectUrl = null;
            }
        };
        const finishOk = () => {
            if (settled) return;
            settled = true;
            cleanup();
            resolve();
        };
        const finishErr = (err: unknown) => {
            if (settled) return;
            settled = true;
            cleanup();
            reject(err instanceof Error ? err : new Error(String(err)));
        };
        const onAbort = () => {
            try {
                audio.pause();
            } catch {
                /* ignore */
            }
            finishOk();
        };

        const safetyTimer = setTimeout(finishOk, 60_000);
        signal.addEventListener('abort', onAbort, { once: true });
        audio.onended = finishOk;
        audio.onerror = () => finishErr(new Error('Audio element playback failed'));

        const playPromise = audio.play();
        if (playPromise && typeof playPromise.catch === 'function') {
            playPromise.catch((err) => finishErr(err));
        }
    });
}

async function speakViaBackendNeural(
    clean: string,
    token: number,
    auth: { tenantId: string; sessionKey: string },
    prefs: VoicePrefs,
    detectedLang: string,
    onDone?: () => void,
): Promise<void> {
    const controller = new AbortController();
    activeAbort = controller;
    neuralSpeaking = true;

    const chunks = splitIntoNaturalChunks(clean, 380);
    let nextPromise: Promise<Blob> | null = null;

    try {
        for (let i = 0; i < chunks.length; i++) {
            if (token !== activePlaybackToken || controller.signal.aborted) {
                return;
            }
            const blobPromise =
                nextPromise ??
                fetchNeuralTtsBlob(chunks[i], auth, prefs, detectedLang, controller.signal);
            if (i + 1 < chunks.length) {
                nextPromise = fetchNeuralTtsBlob(
                    chunks[i + 1],
                    auth,
                    prefs,
                    detectedLang,
                    controller.signal,
                );
                // Prevent unhandled rejection warning if chunk i fails before chunk i+1 is awaited
                nextPromise.catch(() => {});
            } else {
                nextPromise = null;
            }

            const blob = await blobPromise;
            if (token !== activePlaybackToken || controller.signal.aborted) {
                return;
            }
            await playNeuralBlob(blob, token, controller.signal);
        }

        if (token === activePlaybackToken) {
            neuralSpeaking = false;
            if (activeAbort === controller) activeAbort = null;
            onDone?.();
        }
    } catch (err) {
        if (token !== activePlaybackToken || controller.signal.aborted) {
            return;
        }
        cleanupNeuralPlayback();
        console.debug('Neural TTS unavailable, falling back to browser speechSynthesis:', err);
        speakWithBrowserSpeechSynthesis(clean, token, onDone);
    }
}

/**
 * Habla un texto usando síntesis Neural del backend (/api/siren/tts) cuando hay sesión activa
 * y el usuario no eligió explícitamente una voz local del navegador, con respaldo automático
 * offline mediante Web Speech API (`window.speechSynthesis`).
 */
export function speakNaturalText(
    rawText: string,
    onDone?: () => void,
): void {
    const clean = cleanMarkdownForSpeech(rawText);
    if (!clean) {
        onDone?.();
        return;
    }

    const token = ++activePlaybackToken;
    cleanupNeuralPlayback();
    if (typeof window !== 'undefined' && window.speechSynthesis) {
        try {
            window.speechSynthesis.cancel();
        } catch {
            /* ignore */
        }
    }

    const prefs = loadVoicePrefs();
    const detectedLang = detectLanguage(clean);
    const auth = ttsAuthProvider?.();

    const forceBrowserVoice = prefs.voiceURI.startsWith('browser:');
    const canUseNeuralBackend =
        !forceBrowserVoice &&
        Boolean(auth?.tenantId && auth?.sessionKey) &&
        typeof fetch === 'function' &&
        typeof Audio !== 'undefined' &&
        typeof URL !== 'undefined' &&
        typeof URL.createObjectURL === 'function';

    if (canUseNeuralBackend && auth?.tenantId && auth?.sessionKey) {
        void speakViaBackendNeural(
            clean,
            token,
            { tenantId: auth.tenantId, sessionKey: auth.sessionKey },
            prefs,
            detectedLang,
            onDone,
        );
        return;
    }

    speakWithBrowserSpeechSynthesis(clean, token, onDone);
}
