import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ttsPlayer } from '../audio/TTSPlayer';
import * as naturalVoice from '../audio/naturalVoice';
import * as smartVadRecorder from '../audio/smartVadRecorder';
import { useAegisStore } from '../store/useAegisStore';

describe('sirenSlice (CORE-431)', () => {
    let fetchMock: ReturnType<typeof vi.fn>;

    beforeEach(() => {
        vi.restoreAllMocks();
        sessionStorage.clear();
        fetchMock = vi.fn().mockImplementation(() =>
            Promise.resolve(
                new Response(JSON.stringify({}), {
                    status: 200,
                    headers: { 'Content-Type': 'application/json' },
                }),
            ),
        );
        vi.stubGlobal('fetch', fetchMock);

        useAegisStore.getState().logout();
        useAegisStore.setState({
            tenantId: 'tavo',
            sessionKey: 'test-key',
            inputMode: 'text',
            isRecording: false,
            suppressAutoRestart: false,
            isWakewordListening: false,
            sttProvider: 'browser',
            sttReady: false,
            groqKeyDetected: false,
        });
    });

    it('stopSirenStream sets suppressAutoRestart=true and isRecording=false', () => {
        useAegisStore.setState({ isRecording: true, suppressAutoRestart: false });

        useAegisStore.getState().stopSirenStream();

        const state = useAegisStore.getState();
        expect(state.suppressAutoRestart).toBe(true);
        expect(state.isRecording).toBe(false);
    });

    it('restartMicForConversation does not call startSirenStream when suppressAutoRestart=true (autoContinueMic=true and conversation mode)', async () => {
        vi.spyOn(naturalVoice, 'loadVoicePrefs').mockReturnValue({
            voiceURI: '',
            voiceGender: 'female',
            voicePreset: 'female-warm',
            rate: 1.02,
            pitch: 1.0,
            lang: 'es-AR',
            autoContinueMic: true,
            silenceHangoverMs: 2400,
            followupWindowSecs: 8,
            avatarId: 'sol-amber',
            customAvatarUrl: '',
        });

        const startSpy = vi.fn().mockResolvedValue(undefined);
        const originalStart = useAegisStore.getState().startSirenStream;
        useAegisStore.setState({
            inputMode: 'conversation',
            isRecording: false,
            suppressAutoRestart: true,
            startSirenStream: startSpy,
        });

        await useAegisStore.getState().restartMicForConversation();
        expect(startSpy).not.toHaveBeenCalled();

        useAegisStore.setState({ startSirenStream: originalStart });
    });

    it('startSirenStream clears suppressAutoRestart', async () => {
        vi.spyOn(ttsPlayer, 'initialize').mockResolvedValue(undefined);
        vi.spyOn(smartVadRecorder, 'startBreathAwareUtteranceCapture').mockReturnValue({
            stopNow: vi.fn(),
            cancel: vi.fn(),
        });
        useAegisStore.setState({
            suppressAutoRestart: true,
            sttReady: true,
        });

        await useAegisStore.getState().startSirenStream();

        expect(useAegisStore.getState().suppressAutoRestart).toBe(false);
    });

    it('sends always_on_enabled=true when entering wakeword and always_on_enabled=false when exiting to text', async () => {
        useAegisStore.getState().setInputMode('wakeword');

        const wakewordCall = fetchMock.mock.calls.find(
            ([url, init]) =>
                url === '/api/siren/voice-settings' &&
                (init as RequestInit)?.method === 'POST',
        );
        expect(wakewordCall).toBeDefined();
        expect(JSON.parse((wakewordCall?.[1] as RequestInit).body as string)).toEqual({
            always_on_enabled: true,
        });

        fetchMock.mockClear();

        useAegisStore.getState().setInputMode('text');

        const exitCall = fetchMock.mock.calls.find(
            ([url, init]) =>
                url === '/api/siren/voice-settings' &&
                (init as RequestInit)?.method === 'POST',
        );
        expect(exitCall).toBeDefined();
        expect(JSON.parse((exitCall?.[1] as RequestInit).body as string)).toEqual({
            always_on_enabled: false,
        });
        expect(useAegisStore.getState().isRecording).toBe(false);
    });

    it('speaks zero-token greeting on wake_only and closes without tokens on gratitude during followup', async () => {
        vi.spyOn(naturalVoice, 'loadVoicePrefs').mockReturnValue({
            voiceURI: '',
            voiceGender: 'female',
            userGender: 'male',
            personaTone: 'cordial',
            voicePreset: 'female-warm',
            rate: 1.02,
            pitch: 1.0,
            lang: 'es-AR',
            autoContinueMic: false,
            silenceHangoverMs: 2400,
            followupWindowSecs: 10,
            avatarId: 'orb-cyan',
            customAvatarUrl: '',
        });

        const speakSpy = vi
            .spyOn(naturalVoice, 'speakNaturalText')
            .mockImplementation((_text, onDone) => {
                onDone?.();
            });
        const sendSpy = vi.fn().mockResolvedValue(undefined);
        const originalSend = useAegisStore.getState().sendMessage;

        let capturedOnSegmentReady: ((res: { pcmB64: string }) => Promise<void>) | null = null;
        vi.spyOn(smartVadRecorder, 'startContinuousWakeMonitor').mockImplementation((opts) => {
            capturedOnSegmentReady = opts.onSegmentReady as (res: { pcmB64: string }) => Promise<void>;
            return { stopNow: vi.fn(), cancel: vi.fn() };
        });

        useAegisStore.setState({
            inputMode: 'wakeword',
            sttReady: true,
            isRecording: false,
            isWakewordListening: false,
            wakeFollowupUntil: 0,
            sendMessage: sendSpy,
        });

        useAegisStore.getState().startWakewordListener();
        expect(capturedOnSegmentReady).not.toBeNull();

        // 1. Bare wakeword ("Aegis!") -> wake_only: true -> zero-token greeting + arm followup
        fetchMock.mockResolvedValueOnce(
            new Response(
                JSON.stringify({
                    accepted: true,
                    wake_only: true,
                    command: '',
                    transcript: 'Aegis',
                    agent_name: 'Aegis',
                }),
                { status: 200, headers: { 'Content-Type': 'application/json' } },
            ),
        );

        await capturedOnSegmentReady!({ pcmB64: 'AAAA' });
        expect(speakSpy).toHaveBeenCalledTimes(1);
        expect(speakSpy.mock.calls[0][0].toLowerCase()).toContain('señor');
        expect(sendSpy).not.toHaveBeenCalled();
        expect(useAegisStore.getState().wakeFollowupUntil).toBeGreaterThan(Date.now());

        // 2. Gratitude during followup ("Muchas gracias") -> zero-token farewell + disarm followup
        fetchMock.mockResolvedValueOnce(
            new Response(
                JSON.stringify({
                    accepted: true,
                    wake_only: false,
                    command: 'Muchas gracias',
                    transcript: 'Muchas gracias',
                    agent_name: 'Aegis',
                }),
                { status: 200, headers: { 'Content-Type': 'application/json' } },
            ),
        );

        await capturedOnSegmentReady!({ pcmB64: 'BBBB' });
        expect(speakSpy).toHaveBeenCalledTimes(2);
        expect(sendSpy).not.toHaveBeenCalled();
        expect(useAegisStore.getState().wakeFollowupUntil).toBe(0);

        useAegisStore.setState({ sendMessage: originalSend });
    });
});
