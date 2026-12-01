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
});
