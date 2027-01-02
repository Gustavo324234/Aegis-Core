import React, { useRef, useEffect, useLayoutEffect, useState, useCallback, Suspense, lazy } from 'react';
import { motion, AnimatePresence } from 'framer-motion';
import { Loader2 } from 'lucide-react';
import { useShallow } from 'zustand/react/shallow';
import { useAegisStore } from '../store/useAegisStore';
import type { ChatImageAttachment } from '../store/types';
import type { PassiveVoiceEventDetail } from '../store/slices/sirenSlice';
import { getLanguage, useTranslation } from '../i18n';
import { isPureThanks, THANKS_REPLIES_EN, THANKS_REPLIES_ES } from '../utils/thanksReply';
import { loadVoicePrefs } from '../audio/naturalVoice';
import { CatalogModel, MAX_CHAT_IMAGES, resizeImageToAttachment } from './chat/chatUtils';
import { ChatHeader } from './chat/ChatHeader';
import { MessageList } from './chat/MessageList';
import { ChatComposer, type PendingFileAttachment } from './chat/ChatComposer';

const SettingsPanel = lazy(() => import('./SettingsPanel'));
const MusicPlayer = lazy(() => import('./MusicPlayer'));
const AgentActivityPanel = lazy(() =>
    import('./AgentActivityPanel').then((m) => ({ default: m.AgentActivityPanel })),
);
const ModulesAppHub = lazy(() => import('./ModulesAppHub'));
const IntegratedBrowserPanel = lazy(() =>
    import('./browser/IntegratedBrowserPanel').then((m) => ({ default: m.IntegratedBrowserPanel })),
);


const ChatTerminal: React.FC = () => {
    const { t } = useTranslation();
    const {
        messages, sendMessage, cancelGeneration, redirectGeneration, status, isRecording, startSirenStream, stopSirenStream,
        tenantId, sessionKey, isOwner, addSystemMessage, logout, fetchSirenConfig, lastRoutingInfo, taskType, setTaskType,
        voiceEnabled, setVoiceEnabled, agentName, wakePhrase, fetchAgentName,
        inputMode, setInputMode, isWakewordListening,
        nextHistoryBeforeIndex, hasMoreHistory, isLoadingHistory, cleanOnOpen, historyPrependedSeq,
        loadOlderHistory, clearChatView, setCleanOnOpen,
        pendingRetryPrompt, retryPendingMessage, dismissPendingRetry, liveToolProgress,
        browserPanelOpen, setBrowserPanelOpen,
    } = useAegisStore(
        useShallow((s) => ({
            messages: s.messages,
            sendMessage: s.sendMessage,
            cancelGeneration: s.cancelGeneration,
            redirectGeneration: s.redirectGeneration,
            status: s.status,
            isRecording: s.isRecording,
            startSirenStream: s.startSirenStream,
            stopSirenStream: s.stopSirenStream,
            tenantId: s.tenantId,
            sessionKey: s.sessionKey,
            isOwner: s.isOwner,
            addSystemMessage: s.addSystemMessage,
            logout: s.logout,
            fetchSirenConfig: s.fetchSirenConfig,
            lastRoutingInfo: s.lastRoutingInfo,
            taskType: s.taskType,
            setTaskType: s.setTaskType,
            voiceEnabled: s.voiceEnabled,
            setVoiceEnabled: s.setVoiceEnabled,
            agentName: s.agentName,
            wakePhrase: s.wakePhrase,
            fetchAgentName: s.fetchAgentName,
            inputMode: s.inputMode,
            setInputMode: s.setInputMode,
            isWakewordListening: s.isWakewordListening,
            nextHistoryBeforeIndex: s.nextHistoryBeforeIndex,
            hasMoreHistory: s.hasMoreHistory,
            isLoadingHistory: s.isLoadingHistory,
            cleanOnOpen: s.cleanOnOpen,
            historyPrependedSeq: s.historyPrependedSeq,
            loadOlderHistory: s.loadOlderHistory,
            clearChatView: s.clearChatView,
            setCleanOnOpen: s.setCleanOnOpen,
            pendingRetryPrompt: s.pendingRetryPrompt,
            retryPendingMessage: s.retryPendingMessage,
            dismissPendingRetry: s.dismissPendingRetry,
            liveToolProgress: s.liveToolProgress,
            browserPanelOpen: s.browserPanelOpen,
            setBrowserPanelOpen: s.setBrowserPanelOpen,
        })),
    );
    const [avatarPrefs, setAvatarPrefs] = useState(() => loadVoicePrefs());
    const scrollRef = useRef<HTMLDivElement>(null);
    const textareaRef = useRef<HTMLTextAreaElement>(null);
    const fileInputRef = useRef<HTMLInputElement>(null);
    const imageInputRef = useRef<HTMLInputElement>(null);
    const isAtBottom = useRef(true);
    const scrollAnchorRef = useRef<{ mode: 'prepend' | 'reveal-from-empty'; prevScrollHeight: number; prevScrollTop: number } | null>(null);
    const isAdjustingScrollRef = useRef(false);
    const lastLoadTriggerRef = useRef(0);
    const prevScrollTopRef = useRef(0);
    // Keep cleared/empty view clean until the user explicitly asks to load older messages
    const manualHistoryGateRef = useRef(true);
    const touchStartYRef = useRef<number | null>(null);
    const thinkingTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);
    const processingBannerTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);
    const [input, setInput] = useState('');
    const [pendingImages, setPendingImages] = useState<ChatImageAttachment[]>([]);
    const [pendingFiles, setPendingFiles] = useState<PendingFileAttachment[]>([]);
    const isLongInput = input.length > 85 || input.includes('\n');
    const [showProcessingBanner, setShowProcessingBanner] = useState(false);
    const [voiceError, setVoiceError] = useState<string | null>(null);
    const [passiveVoiceStatus, setPassiveVoiceStatus] = useState<PassiveVoiceEventDetail | null>(null);
    const [isUploading, setIsUploading] = useState(false);
    const [showSettings, setShowSettings] = useState(false);
    const [showModulesHub, setShowModulesHub] = useState(false);
    const [modulesInitialView, setModulesInitialView] = useState<string>('store');
    const [targetVideoProjectId, setTargetVideoProjectId] = useState<string | null>(null);
    const [selectedModelId, setSelectedModelId] = useState<string | null>(null);
    const [availableModels, setAvailableModels] = useState<CatalogModel[]>([]);
    const handleSelectModel = (modelId: string | null) => {
        setSelectedModelId(modelId);
        if (pendingRetryPrompt && status !== 'thinking') {
            retryPendingMessage(modelId);
        }
    };

    const scrollToBottom = (behavior: ScrollBehavior = 'smooth') => {
        if (scrollRef.current) {
            scrollRef.current.scrollTo({ top: scrollRef.current.scrollHeight, behavior });
        }
    };

    const triggerLoadOlder = useCallback(async () => {
        const now = Date.now();
        if (isLoadingHistory || !hasMoreHistory || now - lastLoadTriggerRef.current < 350) return;
        const el = scrollRef.current;
        if (!el) return;
        lastLoadTriggerRef.current = now;
        scrollAnchorRef.current = {
            mode: messages.length === 0 ? 'reveal-from-empty' : 'prepend',
            prevScrollHeight: el.scrollHeight,
            prevScrollTop: el.scrollTop,
        };
        isAtBottom.current = false;
        const added = await loadOlderHistory(25);
        if (added === 0) {
            scrollAnchorRef.current = null;
        }
    }, [isLoadingHistory, hasMoreHistory, messages.length, loadOlderHistory]);

    const handleManualHistoryLoad = useCallback(() => {
        manualHistoryGateRef.current = false;
        void triggerLoadOlder();
    }, [triggerLoadOlder]);

    useEffect(() => {
        if (messages.length === 0) {
            manualHistoryGateRef.current = true;
            prevScrollTopRef.current = 0;
        }
    }, [messages.length]);

    useEffect(() => {
        const onOpenSettings = () => setShowSettings(true);
        window.addEventListener('aegis-open-settings', onOpenSettings);
        return () => window.removeEventListener('aegis-open-settings', onOpenSettings);
    }, []);

    const handleScroll = () => {
        if (!scrollRef.current || isAdjustingScrollRef.current) return;
        const { scrollTop, scrollHeight, clientHeight } = scrollRef.current;
        const prevTop = prevScrollTopRef.current;
        prevScrollTopRef.current = scrollTop;
        isAtBottom.current = scrollHeight - scrollTop - clientHeight < 100;
        const isScrollable = scrollHeight > clientHeight + 80;
        const scrolledUp = scrollTop < prevTop - 4;
        if (!manualHistoryGateRef.current && isScrollable && scrolledUp && scrollTop <= 60 && hasMoreHistory && !isLoadingHistory) {
            void triggerLoadOlder();
        }
    };

    const handleWheel = (e: React.WheelEvent<HTMLElement>) => {
        if (!scrollRef.current || e.ctrlKey || manualHistoryGateRef.current) return;
        const { scrollTop, scrollHeight, clientHeight } = scrollRef.current;
        if (scrollHeight > clientHeight + 80 && scrollTop <= 2 && e.deltaY < -8 && hasMoreHistory && !isLoadingHistory) {
            void triggerLoadOlder();
        }
    };

    const handleTouchStart = (e: React.TouchEvent<HTMLElement>) => {
        if (scrollRef.current && scrollRef.current.scrollTop <= 2) {
            touchStartYRef.current = e.touches[0]?.clientY ?? null;
        } else {
            touchStartYRef.current = null;
        }
    };

    const handleTouchEnd = (e: React.TouchEvent<HTMLElement>) => {
        const startY = touchStartYRef.current;
        touchStartYRef.current = null;
        if (startY == null || !scrollRef.current || manualHistoryGateRef.current) return;
        const endY = e.changedTouches[0]?.clientY ?? startY;
        const { scrollTop, scrollHeight, clientHeight } = scrollRef.current;
        if (scrollHeight > clientHeight + 80 && scrollTop <= 2 && endY - startY > 45 && hasMoreHistory && !isLoadingHistory) {
            void triggerLoadOlder();
        }
    };

    useLayoutEffect(() => {
        if (historyPrependedSeq === 0) return;
        const anchor = scrollAnchorRef.current;
        const el = scrollRef.current;
        if (!anchor || !el) return;
        scrollAnchorRef.current = null;
        isAdjustingScrollRef.current = true;
        lastLoadTriggerRef.current = Date.now();
        if (anchor.mode === 'prepend') {
            const delta = el.scrollHeight - anchor.prevScrollHeight;
            el.scrollTop = Math.max(0, anchor.prevScrollTop + delta);
        } else {
            el.scrollTop = el.scrollHeight;
        }
        requestAnimationFrame(() => {
            isAdjustingScrollRef.current = false;
        });
    }, [historyPrependedSeq]);

    useEffect(() => { if (isAtBottom.current && !scrollAnchorRef.current) scrollToBottom('smooth'); }, [messages]);
    useLayoutEffect(() => {
        const el = textareaRef.current;
        if (!el) return;
        const resize = () => {
            el.style.height = 'auto';
            const nextHeight = input ? Math.min(Math.max(el.scrollHeight, 44), 280) : 44;
            el.style.height = `${nextHeight}px`;
        };
        resize();
        window.addEventListener('resize', resize);
        return () => window.removeEventListener('resize', resize);
    }, [input, isLongInput]);
    useEffect(() => {
        if (tenantId && sessionKey) {
            fetchSirenConfig();
            fetchAgentName();
        }
    }, [tenantId, sessionKey, fetchSirenConfig, fetchAgentName]);
    useEffect(() => {
        const handlePrefsChanged = () => setAvatarPrefs(loadVoicePrefs());
        window.addEventListener('aegis-voice-prefs-changed', handlePrefsChanged);
        return () => window.removeEventListener('aegis-voice-prefs-changed', handlePrefsChanged);
    }, []);
    useEffect(() => {
        let transientTimer: ReturnType<typeof setTimeout> | null = null;
        const onPassiveEvent = (e: Event) => {
            const detail = (e as CustomEvent<PassiveVoiceEventDetail>).detail;
            if (!detail) return;
            if (transientTimer) {
                clearTimeout(transientTimer);
                transientTimer = null;
            }
            if (detail.state === 'error' && detail.message) {
                setVoiceError(detail.message);
                setPassiveVoiceStatus(null);
                transientTimer = setTimeout(() => setVoiceError(null), 6000);
                return;
            }
            setPassiveVoiceStatus(detail);
            if (detail.state === 'ignored' || detail.state === 'rejected' || detail.state === 'accepted') {
                transientTimer = setTimeout(() => {
                    setPassiveVoiceStatus((cur) => (cur?.state === detail.state ? { state: 'standby' } : cur));
                }, 4000);
            }
        };
        window.addEventListener('aegis-passive-voice', onPassiveEvent);
        return () => {
            window.removeEventListener('aegis-passive-voice', onPassiveEvent);
            if (transientTimer) clearTimeout(transientTimer);
        };
    }, []);
    useEffect(() => {
        if (status !== 'thinking') {
            if (thinkingTimeoutRef.current) {
                clearTimeout(thinkingTimeoutRef.current);
                thinkingTimeoutRef.current = null;
            }
            if (processingBannerTimeoutRef.current) {
                clearTimeout(processingBannerTimeoutRef.current);
                processingBannerTimeoutRef.current = null;
            }
            setShowProcessingBanner(false);
        }
    }, [status]);

    useEffect(() => {
        if (status === 'thinking' && liveToolProgress) {
            setShowProcessingBanner(true);
            if (thinkingTimeoutRef.current) clearTimeout(thinkingTimeoutRef.current);
            thinkingTimeoutRef.current = setTimeout(() => {
                if (useAegisStore.getState().status === 'thinking') {
                    useAegisStore.getState().addSystemMessage('El motor tardó demasiado en responder. Podés intentar de nuevo.');
                    useAegisStore.getState().setStatus('idle');
                }
                thinkingTimeoutRef.current = null;
            }, 180_000);
        }
    }, [status, liveToolProgress]);

    useEffect(() => {
        if (!tenantId || !sessionKey) return;
        fetch('/api/router/models', {
            headers: { 'x-citadel-tenant': tenantId, 'x-citadel-key': sessionKey },
        })
            .then(r => r.ok ? r.json() : null)
            .then(data => { if (data?.models) setAvailableModels(data.models); })
            .catch(() => {});
    }, [tenantId, sessionKey]);

    const handleStop = () => {
        if (thinkingTimeoutRef.current) {
            clearTimeout(thinkingTimeoutRef.current);
            thinkingTimeoutRef.current = null;
        }
        if (processingBannerTimeoutRef.current) {
            clearTimeout(processingBannerTimeoutRef.current);
            processingBannerTimeoutRef.current = null;
        }
        setShowProcessingBanner(false);
        cancelGeneration();
    };

    const handleSend = () => {
        const currentStatus = useAegisStore.getState().status;
        if (currentStatus === 'thinking') {
            const trimmed = input.trim();
            if (!trimmed) return;
            redirectGeneration(trimmed);
            setInput('');
            setTimeout(() => { isAtBottom.current = true; scrollToBottom('auto'); }, 10);
            return;
        }
        if (!input.trim() && pendingImages.length === 0 && pendingFiles.length === 0) return;

        // Atajo local: "gracias" suelto se responde al instante sin consumir tokens.
        // Si hay ANY pedido junto al agradecimiento, sigue por el flujo normal.
        if (pendingImages.length === 0 && pendingFiles.length === 0 && isPureThanks(input)) {
            const now = Date.now();
            const replies = getLanguage() === 'en' ? THANKS_REPLIES_EN : THANKS_REPLIES_ES;
            const reply = replies[now % replies.length];
            useAegisStore.setState({
                messages: [
                    ...useAegisStore.getState().messages,
                    { id: `user-thanks-${now}`, role: 'user', content: input.trim(), type: 'text', timestamp: now },
                    { id: `aegis-thanks-${now}`, role: 'assistant', content: reply, type: 'text', timestamp: now + 1 },
                ],
                status: 'idle',
                pendingRetryPrompt: null,
                lastSubmittedPrompt: null,
            });
            setInput('');
            setTimeout(() => { isAtBottom.current = true; scrollToBottom('auto'); }, 10);
            return;
        }

        const imgsToSend = pendingImages.length > 0 ? [...pendingImages] : undefined;
        let promptToSend = input.trim();
        if (pendingFiles.length > 0) {
            const fileBlocks = pendingFiles
                .map((f) => {
                    if (f.extractedText && f.extractedText.trim().length > 0) {
                        const snippet = f.extractedText.slice(0, 8000);
                        return `[ATTACHED FILE: ${f.filename}]\n${snippet}\n[/ATTACHED FILE]`;
                    }
                    return `[ATTACHED WORKSPACE FILE: ${f.filename}]`;
                })
                .join('\n\n');
            promptToSend = `${fileBlocks}\n\n${promptToSend || t('composer_file_attached_default')}`;
        }
        sendMessage(promptToSend || 'Analizá esta imagen.', selectedModelId, false, imgsToSend);
        setInput('');
        setPendingImages([]);
        setPendingFiles([]);
        setTimeout(() => { isAtBottom.current = true; scrollToBottom('auto'); }, 10);

        if (thinkingTimeoutRef.current) clearTimeout(thinkingTimeoutRef.current);
        if (processingBannerTimeoutRef.current) clearTimeout(processingBannerTimeoutRef.current);
        setShowProcessingBanner(false);

        processingBannerTimeoutRef.current = setTimeout(() => {
            if (useAegisStore.getState().status === 'thinking') {
                setShowProcessingBanner(true);
            }
            processingBannerTimeoutRef.current = null;
        }, 5_000);

        thinkingTimeoutRef.current = setTimeout(() => {
            if (useAegisStore.getState().status === 'thinking') {
                useAegisStore.getState().addSystemMessage('El motor tardó demasiado en responder. Podés intentar de nuevo.');
                useAegisStore.getState().setStatus('idle');
            }
            thinkingTimeoutRef.current = null;
        }, 120_000);
    };

    const handleKeyPress = (e: React.KeyboardEvent) => {
        if (e.key === 'Enter' && !e.shiftKey) {
            e.preventDefault();
            if (status !== 'thinking' || input.trim().length > 0) {
                handleSend();
            }
        }
    };

    const handleToggleMic = async () => {
        if (isRecording) {
            stopSirenStream();
        } else {
            try {
                setVoiceError(null);
                await startSirenStream();
            } catch (err: unknown) {
                const error = err as Error;
                let msg: string;
                if (error.message?.startsWith('INSECURE_CONTEXT')) {
                    msg = 'El micrófono en navegador requiere http://localhost:8000 o HTTPS.';
                } else if (error.name === 'NotAllowedError') {
                    msg = 'El navegador bloqueó el micrófono. Verificá los permisos de esta página.';
                } else {
                    msg = error.message || 'Error de hardware';
                }
                setVoiceError(msg);
                setTimeout(() => setVoiceError(null), 8000);
            }
        }
    };

    const handleVoiceToggle = () => {
        const isInsecure = window.location.protocol === 'http:' &&
            !['localhost', '127.0.0.1'].includes(window.location.hostname);
        if (!voiceEnabled && isInsecure) {
            alert('La voz requiere HTTPS. Configurá tu dominio con HTTPS para habilitar esta función.');
            return;
        }
        setVoiceEnabled(!voiceEnabled);
    };

    const addImageFiles = async (files: FileList | File[]) => {
        const list = Array.from(files).filter((f) => f.type.startsWith('image/'));
        if (list.length === 0) return;
        const remaining = Math.max(0, MAX_CHAT_IMAGES - pendingImages.length);
        const batch = list.slice(0, remaining);
        if (batch.length === 0) {
            addSystemMessage('Podés adjuntar hasta 4 imágenes por mensaje.');
            return;
        }
        try {
            const converted = await Promise.all(batch.map(resizeImageToAttachment));
            setPendingImages((prev) => [...prev, ...converted].slice(0, MAX_CHAT_IMAGES));
        } catch (err: unknown) {
            const message = err instanceof Error ? err.message : 'Error procesando imagen';
            addSystemMessage(message);
        } finally {
            if (imageInputRef.current) imageInputRef.current.value = '';
        }
    };

    const handlePaste = async (e: React.ClipboardEvent<HTMLTextAreaElement>) => {
        const items = e.clipboardData?.items;
        if (!items) return;
        const imageFiles: File[] = [];
        for (let i = 0; i < items.length; i++) {
            const item = items[i];
            if (item.kind === 'file' && item.type.startsWith('image/')) {
                const f = item.getAsFile();
                if (f) imageFiles.push(f);
            }
        }
        if (imageFiles.length > 0) {
            e.preventDefault();
            await addImageFiles(imageFiles);
        }
    };

    const handleFileUpload = async (file: File) => {
        if (!file || !tenantId || !sessionKey) return;
        if (file.type.startsWith('image/')) {
            await addImageFiles([file]);
            return;
        }
        setIsUploading(true);
        try {
            const formData = new FormData();
            formData.append('file', file);
            const response = await fetch('/api/workspace/upload', {
                method: 'POST',
                headers: { 'x-citadel-tenant': tenantId, 'x-citadel-key': sessionKey },
                body: formData,
            });
            if (!response.ok) {
                const errData = await response.json().catch(() => ({})) as { detail?: string };
                throw new Error(errData.detail || 'Upload failed');
            }
            const data = await response.json().catch(() => ({})) as {
                filename?: string;
                extracted_text?: string | null;
                char_count?: number;
                truncated?: boolean;
            };
            const attachment: PendingFileAttachment = {
                filename: data.filename || file.name,
                extractedText: data.extracted_text ?? undefined,
                charCount: typeof data.char_count === 'number' ? data.char_count : 0,
                truncated: Boolean(data.truncated),
            };
            setPendingFiles((prev) => [...prev.slice(-3), attachment]);
        } catch (err: unknown) {
            const message = err instanceof Error ? err.message : 'Unknown error';
            addSystemMessage(t('file_injection_error', { error: message }));
        } finally {
            setIsUploading(false);
            if (fileInputRef.current) fileInputRef.current.value = '';
        }
    };

    const handleDrop = async (e: React.DragEvent<HTMLDivElement>) => {
        e.preventDefault();
        const file = e.dataTransfer.files?.[0];
        if (file && !isUploading) await handleFileUpload(file);
    };

    return (
        // CORE-126: aegis-screen uses 100% height of body (100svh) to prevent zoom overflow
        <div className="aegis-screen bg-black text-white font-sans flex flex-col lg:flex-row" onDrop={handleDrop} onDragOver={(e) => e.preventDefault()}>
            {/* Chat container */}
            <div style={{ flex: 1, display: 'flex', flexDirection: 'column', minHeight: 0, minWidth: 0, overflow: 'hidden' }} className={browserPanelOpen ? 'hidden lg:flex lg:w-1/2' : 'w-full'}>

                <ChatHeader
                    agentName={agentName}
                    avatarId={avatarPrefs.avatarId}
                    customAvatarUrl={avatarPrefs.customAvatarUrl}
                    status={status}
                    hasMessages={messages.length > 0}
                    browserPanelOpen={browserPanelOpen}
                    onToggleBrowserPanel={() => setBrowserPanelOpen(!browserPanelOpen)}
                    onOpenSettings={() => setShowSettings(true)}
                    onOpenDashboard={() => useAegisStore.getState().setCurrentView('dashboard')}
                    onClearChatView={clearChatView}
                    onExportMarkdown={() => {
                        const dateStr = new Date().toISOString().slice(0, 10);
                        const lines = messages
                            .filter((m) => m.type === 'text' && m.content.trim().length > 0)
                            .map((m) => `## ${m.role === 'user' ? 'User' : m.role === 'assistant' ? (agentName || 'Aegis') : 'System'}\n\n${m.content.trim()}\n`);
                        const blob = new Blob([`# Aegis OS Chat (${dateStr})\n\n${lines.join('\n---\n\n')}`], {
                            type: 'text/markdown;charset=utf-8',
                        });
                        const url = URL.createObjectURL(blob);
                        const a = document.createElement('a');
                        a.href = url;
                        a.download = `aegis-chat-${dateStr}.md`;
                        a.click();
                        URL.revokeObjectURL(url);
                    }}
                    onLogout={logout}
                />

                <MessageList
                    scrollRef={scrollRef}
                    messages={messages}
                    hasMoreHistory={hasMoreHistory}
                    isLoadingHistory={isLoadingHistory}
                    nextHistoryBeforeIndex={nextHistoryBeforeIndex}
                    tenantId={tenantId}
                    sessionKey={sessionKey}
                    agentName={agentName}
                    avatarId={avatarPrefs.avatarId}
                    customAvatarUrl={avatarPrefs.customAvatarUrl}
                    cleanOnOpen={cleanOnOpen}
                    onScroll={handleScroll}
                    onWheel={handleWheel}
                    onTouchStart={handleTouchStart}
                    onTouchEnd={handleTouchEnd}
                    onManualHistoryLoad={handleManualHistoryLoad}
                    onToggleCleanOnOpen={() => { void setCleanOnOpen(!cleanOnOpen); }}
                    onSelectSuggestion={(suggestion) => {
                        setInput(suggestion);
                        textareaRef.current?.focus();
                    }}
                    isGenerating={status === 'thinking'}
                    isOwner={isOwner}
                    lastRoutingModelId={lastRoutingInfo?.model_id ?? null}
                    onRetryWithAlternateModel={(promptText, failedModelId) => {
                        const alt = failedModelId
                            ? availableModels.find(
                                  (m) =>
                                      m.model_id !== failedModelId &&
                                      !m.model_id.endsWith(`/${failedModelId}`),
                              )
                            : undefined;
                        sendMessage(promptText, alt?.model_id ?? null);
                    }}
                    onOpenVideoStudio={(pid) => {
                        setModulesInitialView('aegis.domain.video');
                        setTargetVideoProjectId(pid);
                        setShowModulesHub(true);
                    }}
                />

                {/* Agent Activity — CORE-202 */}
                <Suspense fallback={null}>
                    <AgentActivityPanel />
                </Suspense>

                {/* CORE-248/299: banner de estado enriquecido — aparece tras 5s o de inmediato con progreso en vivo */}
                {status === 'thinking' && (showProcessingBanner || liveToolProgress) && (
                    <motion.div
                        initial={{ opacity: 0, y: 4 }}
                        animate={{ opacity: 1, y: 0 }}
                        exit={{ opacity: 0 }}
                        className="shrink-0 flex flex-col gap-1.5 px-6 py-3 bg-white/5 border-t border-white/5 text-white/70 text-xs font-mono"
                    >
                        <div className="flex items-center gap-3">
                            <Loader2 className="w-3.5 h-3.5 animate-spin text-aegis-cyan shrink-0" />
                            <span className="truncate">
                                {liveToolProgress?.message
                                    ? liveToolProgress.message
                                    : lastRoutingInfo
                                        ? `${lastRoutingInfo.provider} / ${lastRoutingInfo.model_id}`
                                        : 'Procesando...'}
                            </span>
                            {typeof liveToolProgress?.progress === 'number' ? (
                                <span className="text-aegis-cyan ml-auto shrink-0">
                                    {Math.round(Math.min(1, Math.max(0, liveToolProgress.progress)) * 100)}%
                                </span>
                            ) : lastRoutingInfo?.latency_ms != null ? (
                                <span className="text-white/20 ml-auto shrink-0">{lastRoutingInfo.latency_ms}ms</span>
                            ) : null}
                        </div>
                        {typeof liveToolProgress?.progress === 'number' && (
                            <div className="w-full h-1 rounded-full bg-white/10 overflow-hidden">
                                <div
                                    className="h-full bg-aegis-cyan transition-all duration-300"
                                    style={{ width: `${Math.round(Math.min(1, Math.max(0, liveToolProgress.progress)) * 100)}%` }}
                                />
                            </div>
                        )}
                    </motion.div>
                )}

                <ChatComposer
                    input={input}
                    onChangeInput={setInput}
                    isLongInput={isLongInput}
                    status={status}
                    isRecording={isRecording}
                    voiceEnabled={voiceEnabled}
                    inputMode={inputMode}
                    isWakewordListening={isWakewordListening}
                    wakePhrase={wakePhrase}
                    agentName={agentName}
                    voiceError={voiceError}
                    passiveVoiceStatus={passiveVoiceStatus}
                    pendingRetryPrompt={pendingRetryPrompt}
                    pendingImages={pendingImages}
                    onSetPendingImages={setPendingImages}
                    pendingFiles={pendingFiles}
                    onRemovePendingFile={(idx) => setPendingFiles((prev) => prev.filter((_, i) => i !== idx))}
                    isUploading={isUploading}
                    availableModels={availableModels}
                    selectedModelId={selectedModelId}
                    textareaRef={textareaRef}
                    imageInputRef={imageInputRef}
                    fileInputRef={fileInputRef}
                    onSelectModel={handleSelectModel}
                    taskType={taskType}
                    onSelectTaskType={setTaskType}
                    onSetInputMode={setInputMode}
                    onRetryPendingMessage={retryPendingMessage}
                    onDismissPendingRetry={dismissPendingRetry}
                    onKeyPress={handleKeyPress}
                    onPaste={handlePaste}
                    onAddImageFiles={addImageFiles}
                    onFileUpload={handleFileUpload}
                    onVoiceToggle={handleVoiceToggle}
                    onToggleMic={handleToggleMic}
                    onSend={handleSend}
                    onStop={handleStop}
                />
            </div>

            {browserPanelOpen && (
                <div className="w-full h-full lg:w-1/2 lg:h-full shrink-0 min-h-0">
                    <Suspense fallback={<div className="p-6 text-xs text-white/50">{t('browser_loading')}</div>}>
                        <IntegratedBrowserPanel />
                    </Suspense>
                </div>
            )}

            {/* Settings Panel */}
            <AnimatePresence>
                {showSettings && (
                    <Suspense fallback={null}>
                        <SettingsPanel
                            tenantId={tenantId!}
                            sessionKey={sessionKey!}
                            onClose={() => setShowSettings(false)}
                        />
                    </Suspense>
                )}
            </AnimatePresence>

            {/* Video Studio direct launch when clicking a video card inside chat */}
            {showModulesHub && (
                <Suspense fallback={null}>
                    <ModulesAppHub
                        isOpen={showModulesHub}
                        initialView={modulesInitialView}
                        initialVideoProjectId={targetVideoProjectId}
                        onConsumeInitialVideoProject={() => setTargetVideoProjectId(null)}
                        onClose={() => {
                            setShowModulesHub(false);
                            setModulesInitialView('store');
                        }}
                    />
                </Suspense>
            )}

            <Suspense fallback={null}>
                <MusicPlayer />
            </Suspense>
        </div>
    );
};

export default ChatTerminal;
