import type { VoiceGender } from '../../audio/naturalVoice';

export type VoicePrefsPatch = Partial<{
    voiceURI: string;
    voiceGender: VoiceGender;
    voicePreset: string;
    rate: number;
    pitch: number;
    lang: string;
    autoContinueMic: boolean;
    silenceHangoverMs: number;
    followupWindowSecs: number;
}>;

export interface EnrolledProfile {
    id: string;
    label: string;
    sample_count: number;
    dims?: number;
}
