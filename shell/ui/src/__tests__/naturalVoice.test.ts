import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
    NEURAL_VOICES,
    cleanMarkdownForSpeech,
    isSpeakingNow,
    saveVoicePrefs,
    setTtsAuthProvider,
    speakNaturalText,
    stopSpeaking,
} from '../audio/naturalVoice';

describe('naturalVoice backend neural playback & fallback', () => {
    beforeEach(() => {
        localStorage.clear();
        stopSpeaking();
        setTtsAuthProvider(() => ({ tenantId: 'alice', sessionKey: 'key-123' }));
    });

    afterEach(() => {
        stopSpeaking();
        vi.unstubAllGlobals();
        vi.restoreAllMocks();
    });

    it('cleans markdown for fluent speech and includes neural catalog voices', () => {
        expect(cleanMarkdownForSpeech('**Hola** `tavo` [link](https://example.com)')).toBe('Hola tavo link');
        expect(NEURAL_VOICES.some((v) => v.id === 'neural:es-AR-ElenaNeural')).toBe(true);
        expect(NEURAL_VOICES.some((v) => v.id === 'neural:es-AR-TomasNeural')).toBe(true);
    });

    it('strips internal AEGIS/MUSIC/VIDEO/CONTEXT protocol tags before speaking', () => {
        const raw =
            'Listo, todo en orden. [AEGIS_PROJECT_OPTIONS:eyJmb28iOiJiYXIifQ==] [AEGIS_FOLLOWUPS:W3sibGFiZWwiOiJ4In1d] [MUSIC_PLAY:youtube:abc123] [CONTEXT: internal]';
        expect(cleanMarkdownForSpeech(raw)).toBe('Listo, todo en orden.');
    });

    it('requests /api/siren/tts, tracks isSpeakingNow, and revokes object URL on stopSpeaking', async () => {
        const audioBlob = new Blob([new Uint8Array([0xff, 0xfb, 0x90, 0x00])], { type: 'audio/mpeg' });
        const fetchMock = vi.fn().mockResolvedValue({
            ok: true,
            status: 200,
            blob: vi.fn().mockResolvedValue(audioBlob),
        } as unknown as Response);
        vi.stubGlobal('fetch', fetchMock);

        const createObjectURL = vi.fn().mockReturnValue('blob:mock-audio-1');
        const revokeObjectURL = vi.fn();
        const OriginalURL = globalThis.URL;
        class MockUrl extends OriginalURL {
            static createObjectURL = createObjectURL;
            static revokeObjectURL = revokeObjectURL;
        }
        vi.stubGlobal('URL', MockUrl);

        class MockAudio {
            static instances: MockAudio[] = [];
            onended: (() => void) | null = null;
            onerror: (() => void) | null = null;
            play = vi.fn().mockResolvedValue(undefined);
            pause = vi.fn();
            removeAttribute = vi.fn();
            load = vi.fn();
            constructor(public src: string) {
                MockAudio.instances.push(this);
            }
        }
        vi.stubGlobal('Audio', MockAudio as unknown as typeof Audio);

        saveVoicePrefs({ voiceURI: '', voiceGender: 'male', rate: 1.0, pitch: 0.95 });

        const onDone = vi.fn();
        speakNaturalText('Hola mundo neural.', onDone);

        await vi.waitFor(() => {
            expect(fetchMock).toHaveBeenCalledTimes(1);
            expect(MockAudio.instances.length).toBeGreaterThan(0);
            expect(MockAudio.instances[0].onended).toBeTypeOf('function');
        });

        expect(fetchMock).toHaveBeenCalledWith(
            '/api/siren/tts',
            expect.objectContaining({
                method: 'POST',
                headers: expect.objectContaining({
                    'x-citadel-tenant': 'alice',
                    'x-citadel-key': 'key-123',
                }),
            }),
        );
        expect(isSpeakingNow()).toBe(true);

        MockAudio.instances[0].onended?.();
        await vi.waitFor(() => {
            expect(onDone).toHaveBeenCalledTimes(1);
        });
        expect(isSpeakingNow()).toBe(false);
        expect(revokeObjectURL).toHaveBeenCalledWith('blob:mock-audio-1');
    });

    it('falls back gracefully to speechSynthesis when backend TTS fails', async () => {
        const fetchMock = vi.fn().mockResolvedValue(new Response('Upstream error', { status: 502 }));
        vi.stubGlobal('fetch', fetchMock);
        const OriginalURL = globalThis.URL;
        class MockUrl extends OriginalURL {
            static createObjectURL = vi.fn();
            static revokeObjectURL = vi.fn();
        }
        vi.stubGlobal('URL', MockUrl);
        vi.stubGlobal('Audio', class {} as unknown as typeof Audio);

        const speakMock = vi.fn((utt: { onend?: () => void }) => {
            utt.onend?.();
        });
        vi.stubGlobal('speechSynthesis', {
            speaking: false,
            cancel: vi.fn(),
            getVoices: vi.fn().mockReturnValue([]),
            addEventListener: vi.fn(),
            removeEventListener: vi.fn(),
            speak: speakMock,
        });
        vi.stubGlobal(
            'SpeechSynthesisUtterance',
            class {
                text: string;
                lang = '';
                rate = 1;
                pitch = 1;
                voice = null;
                onend: (() => void) | null = null;
                onerror: (() => void) | null = null;
                constructor(text: string) {
                    this.text = text;
                }
            },
        );

        const onDone = vi.fn();
        speakNaturalText('Probando respaldo local.', onDone);

        await vi.waitFor(() => {
            expect(speakMock).toHaveBeenCalledTimes(1);
            expect(onDone).toHaveBeenCalledTimes(1);
        });
        expect(isSpeakingNow()).toBe(false);
    });
});
