import React, { useState, useEffect, useCallback } from 'react';
import { useShallow } from 'zustand/react/shallow';
import { useAegisStore } from '../store/useAegisStore';
import {
    getScoredVoices,
    loadVoicePrefs,
    saveVoicePrefs,
    speakNaturalText,
    stopSpeaking,
    ScoredVoice,
    VoiceGender,
    VOICE_STYLE_PRESETS,
} from '../audio/naturalVoice';
import { recordFixedSamplePcm16, playWakeChime } from '../audio/smartVadRecorder';
import SirenActivationCard from './siren/SirenActivationCard';
import SirenVoiceCard from './siren/SirenVoiceCard';
import SirenAdvancedCloudCard from './siren/SirenAdvancedCloudCard';
import type { VoicePrefsPatch } from './siren/types';

const SirenConfigTab: React.FC<{ hideDuplicateVoiceSelector?: boolean }> = ({
    hideDuplicateVoiceSelector = false,
}) => {
    const { tenantId, sessionKey, voiceEnabled, setVoiceEnabled, fetchSirenConfig, setInputMode, setWakePhrase } = useAegisStore(
        useShallow((s) => ({
            tenantId: s.tenantId,
            sessionKey: s.sessionKey,
            voiceEnabled: s.voiceEnabled,
            setVoiceEnabled: s.setVoiceEnabled,
            fetchSirenConfig: s.fetchSirenConfig,
            setInputMode: s.setInputMode,
            setWakePhrase: s.setWakePhrase,
        })),
    );

    const initialPrefs = loadVoicePrefs();
    const [voiceURI, setVoiceURI] = useState<string>(initialPrefs.voiceURI);
    const [voiceGender, setVoiceGender] = useState<VoiceGender>(initialPrefs.voiceGender || 'female');
    const [voicePreset, setVoicePreset] = useState<string>(initialPrefs.voicePreset || 'female-warm');
    const [rate, setRate] = useState<number>(initialPrefs.rate);
    const [pitch, setPitch] = useState<number>(initialPrefs.pitch);
    const [micLang, setMicLang] = useState<string>(initialPrefs.lang || 'es-AR');
    const [autoContinueMic, setAutoContinueMic] = useState<boolean>(initialPrefs.autoContinueMic);
    const [silenceHangoverMs, setSilenceHangoverMs] = useState<number>(initialPrefs.silenceHangoverMs ?? 2400);
    const [availableVoices, setAvailableVoices] = useState<ScoredVoice[]>([]);
    const [isTestingVoice, setIsTestingVoice] = useState(false);
    const [savedToast, setSavedToast] = useState(false);

    // Activación en tenant, frase libre y biometría multi-voz (EPIC 63)
    const [agentName, setAgentName] = useState('Aegis');
    const [wakePhraseInput, setWakePhraseInput] = useState('Aegis escuchame');
    const [savingWakePhrase, setSavingWakePhrase] = useState(false);
    const [alwaysOnEnabled, setAlwaysOnEnabled] = useState(true);
    const [togglingAlwaysOn, setTogglingAlwaysOn] = useState(false);
    const [daemonConnected, setDaemonConnected] = useState(false);
    const [downloadingInstaller, setDownloadingInstaller] = useState(false);
    const [sttReady, setSttReady] = useState(false);
    const [inlineGroqKey, setInlineGroqKey] = useState('');
    const [savingGroqKey, setSavingGroqKey] = useState(false);
    const [enrolledProfiles, setEnrolledProfiles] = useState<Array<{ id: string; label: string; sample_count: number; dims?: number }>>([]);
    const [gateEnabled, setGateEnabled] = useState(true);
    const [enrollLabel, setEnrollLabel] = useState('Mi voz');
    const [recordedSamples, setRecordedSamples] = useState<(string | null)[]>([null, null, null]);
    const [activeSampleIdx, setActiveSampleIdx] = useState<number | null>(null);
    const [enrollLevel, setEnrollLevel] = useState<number>(0);
    const [isEnrolling, setIsEnrolling] = useState(false);
    const [isSavingVoice, setIsSavingVoice] = useState(false);
    const [isTestingSpeaker, setIsTestingSpeaker] = useState(false);
    const [biometricStatusMsg, setBiometricStatusMsg] = useState<string | null>(null);

    const isInsecureBrowserHttp =
        typeof window !== 'undefined' &&
        window.location.protocol === 'http:' &&
        !['localhost', '127.0.0.1'].includes(window.location.hostname);

    // Opciones avanzadas cloud (plegadas por defecto)
    const [showAdvancedCloud, setShowAdvancedCloud] = useState(false);
    const [provider, setProvider] = useState('browser');
    const [apiKey, setApiKey] = useState('');
    const [sttProvider, setSttProvider] = useState('browser');
    const [sttApiKey, setSttApiKey] = useState('');
    const [showKey, setShowKey] = useState(false);
    const [showSttKey, setShowSttKey] = useState(false);
    const [isSavingCloud, setIsSavingCloud] = useState(false);

    const refreshBrowserVoices = useCallback((genderOverride?: VoiceGender) => {
        const g = genderOverride ?? loadVoicePrefs().voiceGender ?? 'female';
        const sorted = getScoredVoices('es', g);
        setAvailableVoices(sorted);
    }, []);

    useEffect(() => {
        refreshBrowserVoices(voiceGender);
        if (typeof window !== 'undefined' && window.speechSynthesis) {
            window.speechSynthesis.onvoiceschanged = () => refreshBrowserVoices();
        }
        return () => {
            if (typeof window !== 'undefined' && window.speechSynthesis) {
                window.speechSynthesis.onvoiceschanged = null;
            }
        };
    }, [refreshBrowserVoices, voiceGender]);

    const applyVoiceSettingsPayload = useCallback((data: {
        profiles?: Array<{ id: string; label: string; sample_count: number; dims?: number }>;
        gate_enabled?: boolean;
        agent_name?: string;
        wake_phrase?: string;
        always_on_enabled?: boolean;
        groq_key_detected?: boolean;
        stt_ready?: boolean;
        daemon_connected?: boolean;
    }) => {
        setEnrolledProfiles(data.profiles || []);
        setGateEnabled(data.gate_enabled !== false);
        if (data.agent_name) setAgentName(data.agent_name);
        if (typeof data.wake_phrase === 'string' && data.wake_phrase.trim()) {
            setWakePhraseInput(data.wake_phrase);
        }
        if (typeof data.always_on_enabled === 'boolean') {
            setAlwaysOnEnabled(data.always_on_enabled);
        }
        setSttReady(!!data.stt_ready || !!data.groq_key_detected);
        setDaemonConnected(!!data.daemon_connected);
    }, []);

    const loadBiometricsState = useCallback(async () => {
        if (!tenantId || !sessionKey) return;
        try {
            const res = await fetch('/api/siren/voice-settings', {
                headers: {
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
            });
            if (res.ok) {
                const data = await res.json();
                applyVoiceSettingsPayload(data);
            }
        } catch {
            // best-effort
        }
    }, [tenantId, sessionKey, applyVoiceSettingsPayload]);

    useEffect(() => {
        if (!tenantId || !sessionKey) return;
        fetch('/api/siren/config', {
            headers: {
                'x-citadel-tenant': tenantId,
                'x-citadel-key': sessionKey,
            },
        })
            .then((r) => (r.ok ? r.json() : null))
            .then((data) => {
                if (data) {
                    setProvider(data.provider || 'browser');
                    setApiKey(data.api_key || '');
                    setSttProvider(data.stt_provider || 'browser');
                    setSttApiKey(data.stt_api_key || '');
                    setSttReady(!!data.stt_ready);
                }
            })
            .catch(() => {});
        loadBiometricsState();

        const interval = setInterval(() => {
            loadBiometricsState();
        }, 8000);
        return () => clearInterval(interval);
    }, [tenantId, sessionKey, loadBiometricsState]);

    const handleUpdatePrefs = (patch: VoicePrefsPatch) => {
        const next = saveVoicePrefs(patch);
        setVoiceURI(next.voiceURI);
        setVoiceGender(next.voiceGender);
        setVoicePreset(next.voicePreset);
        setRate(next.rate);
        setPitch(next.pitch);
        setMicLang(next.lang);
        setAutoContinueMic(next.autoContinueMic);
        setSilenceHangoverMs(next.silenceHangoverMs ?? 2400);
        refreshBrowserVoices(next.voiceGender);
        setSavedToast(true);
        setTimeout(() => setSavedToast(false), 2000);
    };

    const postVoiceSettings = async (payload: Record<string, unknown>) => {
        const res = await fetch('/api/siren/voice-settings', {
            method: 'POST',
            headers: {
                'Content-Type': 'application/json',
                'x-citadel-tenant': tenantId || '',
                'x-citadel-key': sessionKey || '',
            },
            body: JSON.stringify(payload),
        });
        const data = await res.json();
        if (!res.ok) {
            throw new Error(data.error || data.message || 'No se pudo guardar la configuración');
        }
        applyVoiceSettingsPayload(data);
        return data;
    };

    const handleToggleAlwaysOn = async () => {
        if (!tenantId || !sessionKey || togglingAlwaysOn) return;
        const next = !alwaysOnEnabled;
        setAlwaysOnEnabled(next);
        setTogglingAlwaysOn(true);
        try {
            await postVoiceSettings({ always_on_enabled: next });
            setInputMode(next ? 'wakeword' : 'text');
            setBiometricStatusMsg(
                next
                    ? `✓ Escucha por frase activada ("${wakePhraseInput || `${agentName} escuchame`}").`
                    : '✓ Escucha continua pausada (Alt+Shift+A sigue funcionando cuando quieras).'
            );
        } catch (err) {
            setAlwaysOnEnabled(!next);
            setBiometricStatusMsg(`✕ ${err instanceof Error ? err.message : String(err)}`);
        } finally {
            setTogglingAlwaysOn(false);
        }
    };

    const handleSaveWakePhrase = async (phraseOverride?: string) => {
        if (!tenantId || !sessionKey) return;
        const phrase = (phraseOverride ?? wakePhraseInput).trim();
        if (!phrase) return;
        setWakePhraseInput(phrase);
        setSavingWakePhrase(true);
        try {
            const updated = await postVoiceSettings({ wake_phrase: phrase });
            const savedCustom = typeof updated?.custom_wake_phrase === 'string'
                ? updated.custom_wake_phrase.trim()
                : phrase;
            setWakePhrase(savedCustom || null);
            setBiometricStatusMsg(`✓ Frase de activación guardada: "${phrase}".`);
        } catch (err) {
            setBiometricStatusMsg(`✕ ${err instanceof Error ? err.message : String(err)}`);
        } finally {
            setSavingWakePhrase(false);
        }
    };

    const handleSaveInlineGroqKey = async (e: React.FormEvent) => {
        e.preventDefault();
        if (!tenantId || !sessionKey || !inlineGroqKey.trim()) return;
        setSavingGroqKey(true);
        try {
            await postVoiceSettings({ groq_api_key: inlineGroqKey.trim() });
            setInlineGroqKey('');
            await fetchSirenConfig();
            setBiometricStatusMsg('✓ Groq Whisper Turbo activado para este tenant.');
        } catch (err) {
            setBiometricStatusMsg(`✕ ${err instanceof Error ? err.message : String(err)}`);
        } finally {
            setSavingGroqKey(false);
        }
    };

    const handleDownloadPcActivator = async () => {
        if (!tenantId || !sessionKey || downloadingInstaller) return;
        setDownloadingInstaller(true);
        try {
            const res = await fetch('/api/siren/desktop-daemon/installer', {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
                body: JSON.stringify({ base_url: window.location.origin }),
            });
            const data = await res.json();
            if (!res.ok || !data.script) {
                throw new Error(data.error || 'No se pudo generar el activador para PC');
            }
            const blob = new Blob([data.script], { type: 'application/x-bat;charset=utf-8' });
            const url = URL.createObjectURL(blob);
            const a = document.createElement('a');
            a.href = url;
            a.download = data.filename || `activar-voz-aegis-${tenantId}.bat`;
            document.body.appendChild(a);
            a.click();
            a.remove();
            URL.revokeObjectURL(url);
            setBiometricStatusMsg(
                `✓ Descargado "${a.download}". Ejecutalo con doble clic una vez y tu PC queda escuchando en segundo plano.`
            );
        } catch (err) {
            setBiometricStatusMsg(`✕ ${err instanceof Error ? err.message : String(err)}`);
        } finally {
            setDownloadingInstaller(false);
        }
    };

    const handleToggleGate = async () => {
        if (!tenantId || !sessionKey) return;
        const next = !gateEnabled;
        setGateEnabled(next);
        try {
            await postVoiceSettings({ gate_enabled: next });
        } catch {
            setGateEnabled(!next);
        }
    };

    const submitSamplesToServer = async (samples: string[]) => {
        if (!tenantId || !sessionKey || !enrollLabel.trim() || samples.length === 0) return;
        setIsSavingVoice(true);
        try {
            const res = await fetch('/api/siren/voices/enroll', {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
                body: JSON.stringify({
                    label: enrollLabel.trim(),
                    samples_pcm_b64: samples,
                    sample_rate: 16000,
                }),
            });
            const data = await res.json();
            if (res.ok && data.success) {
                playWakeChime('done');
                setRecordedSamples([null, null, null]);
                setBiometricStatusMsg(
                    `✓ Voz "${enrollLabel.trim()}" guardada con ${samples.length} muestra(s).`
                );
                await loadBiometricsState();
            } else {
                setBiometricStatusMsg(`✕ Error al registrar voz: ${data.error || data.message || 'Audio muy bajo'}`);
            }
        } finally {
            setIsSavingVoice(false);
        }
    };

    const handleRecordSingleSample = async (idx: number) => {
        if (!tenantId || !sessionKey || isEnrolling || isTestingSpeaker || isSavingVoice) return;
        setIsEnrolling(true);
        setActiveSampleIdx(idx);
        setBiometricStatusMsg(null);
        try {
            playWakeChime('ready');
            const rec = await recordFixedSamplePcm16(3000, (rms) => setEnrollLevel(Math.min(1, rms * 10)));
            setRecordedSamples((prev) => {
                const copy = [...prev];
                copy[idx] = rec.pcmB64;
                return copy;
            });
            playWakeChime('done');
            setBiometricStatusMsg(`✓ Muestra ${idx + 1}/3 grabada. Podés grabar las que falten o guardar.`);
        } catch (err) {
            setBiometricStatusMsg(`✕ No se pudo acceder al micrófono: ${err instanceof Error ? err.message : String(err)}`);
        } finally {
            setIsEnrolling(false);
            setActiveSampleIdx(null);
            setEnrollLevel(0);
        }
    };

    const handleRecordAllThreeGuided = async () => {
        if (!tenantId || !sessionKey || !enrollLabel.trim() || isEnrolling || isSavingVoice) return;
        setIsEnrolling(true);
        setBiometricStatusMsg(null);
        try {
            const samples: string[] = [];
            for (let idx = 0; idx < 3; idx++) {
                setActiveSampleIdx(idx);
                playWakeChime('ready');
                const rec = await recordFixedSamplePcm16(3000, (rms) => setEnrollLevel(Math.min(1, rms * 10)));
                samples.push(rec.pcmB64);
                setRecordedSamples((prev) => {
                    const copy = [...prev];
                    copy[idx] = rec.pcmB64;
                    return copy;
                });
                if (idx < 2) {
                    await new Promise((r) => setTimeout(r, 1200));
                }
            }
            setActiveSampleIdx(null);
            setEnrollLevel(0);
            await submitSamplesToServer(samples);
        } catch (err) {
            setBiometricStatusMsg(`✕ No se pudo acceder al micrófono: ${err instanceof Error ? err.message : String(err)}`);
        } finally {
            setIsEnrolling(false);
            setActiveSampleIdx(null);
            setEnrollLevel(0);
        }
    };

    const handleSubmitRecordedSamples = async () => {
        const valid = recordedSamples.filter((s): s is string => typeof s === 'string' && s.length > 0);
        if (valid.length === 0) return;
        try {
            await submitSamplesToServer(valid);
        } catch (err) {
            setBiometricStatusMsg(`✕ Error guardando muestras: ${err instanceof Error ? err.message : String(err)}`);
        }
    };

    const handleTestSpeakerRecognition = async () => {
        if (!tenantId || !sessionKey || isTestingSpeaker || isEnrolling) return;
        setIsTestingSpeaker(true);
        setBiometricStatusMsg('Hablá durante 3 segundos para probar tu reconocimiento...');
        try {
            playWakeChime('ready');
            const rec = await recordFixedSamplePcm16(3000, (rms) => setEnrollLevel(Math.min(1, rms * 10)));
            const res = await fetch('/api/siren/voices/verify-test', {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
                body: JSON.stringify({ pcm_b64: rec.pcmB64, sample_rate: 16000 }),
            });
            const data = await res.json();
            const pct = Math.round((data.score ?? 0) * 100);
            if (data.accepted) {
                playWakeChime('done');
                setBiometricStatusMsg(
                    data.matched_label
                        ? `✓ Voz reconocida: "${data.matched_label}" (${pct}% similitud)`
                        : '✓ Sin filtro activo aún (grabá muestras para restringir accesos).'
                );
            } else {
                playWakeChime('rejected');
                setBiometricStatusMsg(`✕ Voz rechazada (${pct}% < ${Math.round((data.threshold ?? 0.78) * 100)}% requerido).`);
            }
        } catch (err) {
            setBiometricStatusMsg(`✕ Error probando micrófono: ${err instanceof Error ? err.message : String(err)}`);
        } finally {
            setIsTestingSpeaker(false);
            setEnrollLevel(0);
        }
    };

    const handleDeleteEnrolledVoice = async (id: string) => {
        if (!tenantId || !sessionKey) return;
        await fetch(`/api/siren/voices/enrolled/${encodeURIComponent(id)}`, {
            method: 'DELETE',
            headers: {
                'x-citadel-tenant': tenantId,
                'x-citadel-key': sessionKey,
            },
        });
        await loadBiometricsState();
    };

    const handleSelectPreset = (presetId: string) => {
        const found = VOICE_STYLE_PRESETS.find((p) => p.id === presetId);
        if (!found) return;
        handleUpdatePrefs({
            voicePreset: found.id,
            voiceGender: found.gender,
            voiceURI: '', // Selección automática de la mejor voz para ese género
            rate: found.rate,
            pitch: found.pitch,
        });
    };

    const handleTestVoice = () => {
        if (isTestingVoice) {
            stopSpeaking();
            setIsTestingVoice(false);
            return;
        }
        setIsTestingVoice(true);
        const sampleText = micLang.startsWith('en')
            ? "Hi! I'm your personal assistant. How can I help you today?"
            : voiceGender === 'male'
            ? '¡Hola! Soy tu asistente personal. Configuré mi voz masculina para sonar clara, natural y sin tono robótico.'
            : '¡Hola! Soy tu asistente personal. Configuré mi voz femenina para sonar cálida, fluida y natural.';
        speakNaturalText(sampleText, () => {
            setIsTestingVoice(false);
        });
    };

    const handleSaveCloudConfig = async (e: React.FormEvent) => {
        e.preventDefault();
        if (!tenantId || !sessionKey) return;
        setIsSavingCloud(true);
        try {
            const response = await fetch('/api/siren/config', {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
                body: JSON.stringify({
                    provider,
                    api_key: apiKey,
                    voice_id: '',
                    stt_provider: sttProvider,
                    stt_api_key: sttApiKey,
                }),
            });
            if (response.ok) {
                await fetchSirenConfig();
                setSavedToast(true);
                setTimeout(() => setSavedToast(false), 2500);
            }
        } finally {
            setIsSavingCloud(false);
        }
    };

    const topVoice = availableVoices[0];
    const hasNativeMaleVoice = availableVoices.some((v) => v.gender === 'male');
    const recordedCount = recordedSamples.filter(Boolean).length;
    const samplePrompts = [
        `"${wakePhraseInput || `${agentName} escuchame`}, revisá mis recordatorios"`,
        `"Anotá diez mil pesos de supermercado en gastos"`,
        `"Contame qué tengo agendado para mañana a la mañana"`,
    ];

    return (
        <div className="space-y-6 max-h-[70vh] overflow-y-auto pr-2 custom-scrollbar">
            <SirenActivationCard
                tenantId={tenantId}
                daemonConnected={daemonConnected}
                sttReady={sttReady}
                alwaysOnEnabled={alwaysOnEnabled}
                togglingAlwaysOn={togglingAlwaysOn}
                downloadingInstaller={downloadingInstaller}
                inlineGroqKey={inlineGroqKey}
                savingGroqKey={savingGroqKey}
                savingWakePhrase={savingWakePhrase}
                wakePhraseInput={wakePhraseInput}
                agentName={agentName}
                isInsecureBrowserHttp={isInsecureBrowserHttp}
                gateEnabled={gateEnabled}
                enrollLabel={enrollLabel}
                isEnrolling={isEnrolling}
                isTestingSpeaker={isTestingSpeaker}
                isSavingVoice={isSavingVoice}
                activeSampleIdx={activeSampleIdx}
                recordedSamples={recordedSamples}
                samplePrompts={samplePrompts}
                recordedCount={recordedCount}
                enrollLevel={enrollLevel}
                biometricStatusMsg={biometricStatusMsg}
                enrolledProfiles={enrolledProfiles}
                setInlineGroqKey={setInlineGroqKey}
                setWakePhraseInput={setWakePhraseInput}
                setEnrollLabel={setEnrollLabel}
                handleToggleAlwaysOn={handleToggleAlwaysOn}
                handleDownloadPcActivator={handleDownloadPcActivator}
                handleSaveInlineGroqKey={handleSaveInlineGroqKey}
                handleSaveWakePhrase={handleSaveWakePhrase}
                handleToggleGate={handleToggleGate}
                handleRecordAllThreeGuided={handleRecordAllThreeGuided}
                handleTestSpeakerRecognition={handleTestSpeakerRecognition}
                handleRecordSingleSample={handleRecordSingleSample}
                handleSubmitRecordedSamples={handleSubmitRecordedSamples}
                handleDeleteEnrolledVoice={handleDeleteEnrolledVoice}
            />
            <SirenVoiceCard
                hideDuplicateVoiceSelector={hideDuplicateVoiceSelector}
                voiceEnabled={voiceEnabled}
                setVoiceEnabled={setVoiceEnabled}
                voicePreset={voicePreset}
                voiceURI={voiceURI}
                voiceGender={voiceGender}
                topVoice={topVoice}
                hasNativeMaleVoice={hasNativeMaleVoice}
                isTestingVoice={isTestingVoice}
                pitch={pitch}
                rate={rate}
                micLang={micLang}
                autoContinueMic={autoContinueMic}
                silenceHangoverMs={silenceHangoverMs}
                savedToast={savedToast}
                availableVoices={availableVoices}
                handleSelectPreset={handleSelectPreset}
                handleUpdatePrefs={handleUpdatePrefs}
                handleTestVoice={handleTestVoice}
            />
            <SirenAdvancedCloudCard
                showAdvancedCloud={showAdvancedCloud}
                setShowAdvancedCloud={setShowAdvancedCloud}
                sttProvider={sttProvider}
                setSttProvider={setSttProvider}
                sttApiKey={sttApiKey}
                setSttApiKey={setSttApiKey}
                showSttKey={showSttKey}
                setShowSttKey={setShowSttKey}
                provider={provider}
                setProvider={setProvider}
                apiKey={apiKey}
                setApiKey={setApiKey}
                showKey={showKey}
                setShowKey={setShowKey}
                isSavingCloud={isSavingCloud}
                handleSaveCloudConfig={handleSaveCloudConfig}
            />
        </div>
    );
};

export default SirenConfigTab;
