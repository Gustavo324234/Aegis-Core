import React, { useEffect, useRef, useState } from 'react';
import { motion } from 'framer-motion';
import {
    Send,
    AlertCircle,
    Mic,
    MicOff,
    Radio,
    Paperclip,
    FileText,
    Image as ImageIcon,
    Loader2,
    Volume2,
    VolumeX,
    ChevronDown,
    Check,
    X,
    RefreshCw,
    Square,
} from 'lucide-react';
import { useTranslation } from '../../i18n';
import type { ChatImageAttachment, PendingRetryPrompt, TaskTypeValue } from '../../store/types';
import type { PassiveVoiceEventDetail } from '../../store/slices/sirenSlice';
import { BrowserLivePill } from '../browser/BrowserLivePill';
import { CatalogModel, MAX_CHAT_IMAGES, cn } from './chatUtils';

export interface PendingFileAttachment {
    filename: string;
    extractedText?: string;
    charCount: number;
    truncated?: boolean;
}

interface ChatComposerProps {
    input: string;
    onChangeInput: (v: string) => void;
    isLongInput: boolean;
    status: string;
    isRecording: boolean;
    voiceEnabled: boolean;
    inputMode: string;
    isWakewordListening: boolean;
    wakePhrase?: string | null;
    agentName?: string | null;
    voiceError: string | null;
    passiveVoiceStatus: PassiveVoiceEventDetail | null;
    pendingRetryPrompt: PendingRetryPrompt | null;
    pendingImages: ChatImageAttachment[];
    onSetPendingImages: React.Dispatch<React.SetStateAction<ChatImageAttachment[]>>;
    pendingFiles: PendingFileAttachment[];
    onRemovePendingFile: (index: number) => void;
    isUploading: boolean;
    availableModels: CatalogModel[];
    selectedModelId: string | null;
    textareaRef: React.RefObject<HTMLTextAreaElement>;
    imageInputRef: React.RefObject<HTMLInputElement>;
    fileInputRef: React.RefObject<HTMLInputElement>;
    onSelectModel: (modelId: string | null) => void;
    taskType?: TaskTypeValue;
    onSelectTaskType?: (mode: TaskTypeValue) => void;
    onSetInputMode: (mode: 'text' | 'wakeword') => void;
    onRetryPendingMessage: (modelOverride?: string | null) => void;
    onDismissPendingRetry: () => void;
    onKeyPress: (e: React.KeyboardEvent) => void;
    onPaste: (e: React.ClipboardEvent<HTMLTextAreaElement>) => Promise<void>;
    onAddImageFiles: (files: FileList | File[]) => Promise<void>;
    onFileUpload: (file: File) => Promise<void>;
    onVoiceToggle: () => void;
    onToggleMic: () => Promise<void>;
    onSend: () => void;
    onStop: () => void;
}

export const ChatComposer: React.FC<ChatComposerProps> = ({
    input,
    onChangeInput,
    isLongInput,
    status,
    isRecording,
    voiceEnabled,
    inputMode,
    isWakewordListening,
    wakePhrase,
    agentName,
    voiceError,
    passiveVoiceStatus,
    pendingRetryPrompt,
    pendingImages,
    onSetPendingImages,
    pendingFiles,
    onRemovePendingFile,
    isUploading,
    availableModels,
    selectedModelId,
    textareaRef,
    imageInputRef,
    fileInputRef,
    onSelectModel,
    taskType = 'chat',
    onSelectTaskType,
    onSetInputMode,
    onRetryPendingMessage,
    onDismissPendingRetry,
    onKeyPress,
    onPaste,
    onAddImageFiles,
    onFileUpload,
    onVoiceToggle,
    onToggleMic,
    onSend,
    onStop,
}) => {
    const { t, lang } = useTranslation();
    const [showModelPicker, setShowModelPicker] = useState(false);
    const modelPickerRef = useRef<HTMLDivElement>(null);

    useEffect(() => {
        if (!showModelPicker) return;
        const handleClickOutside = (e: MouseEvent) => {
            if (modelPickerRef.current && !modelPickerRef.current.contains(e.target as Node)) {
                setShowModelPicker(false);
            }
        };
        document.addEventListener('mousedown', handleClickOutside);
        return () => document.removeEventListener('mousedown', handleClickOutside);
    }, [showModelPicker]);

    useEffect(() => {
        const handleGlobalShortcut = (e: KeyboardEvent) => {
            if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
                e.preventDefault();
                textareaRef.current?.focus();
            }
        };
        window.addEventListener('keydown', handleGlobalShortcut);
        return () => window.removeEventListener('keydown', handleGlobalShortcut);
    }, [textareaRef]);

    const agentModes: Array<{ id: TaskTypeValue; labelEn: string; labelEs: string }> = [
        { id: 'chat', labelEn: '⚡ Fast', labelEs: '⚡ Rápido' },
        { id: 'analysis', labelEn: '🔎 Research', labelEs: '🔎 Investigación' },
        { id: 'coding', labelEn: '💻 Code', labelEs: '💻 Código' },
        { id: 'planning', labelEn: '🧭 Plan', labelEs: '🧭 Plan' },
    ];

    const handlePickModel = (modelId: string | null) => {
        setShowModelPicker(false);
        onSelectModel(modelId);
    };

    return (
                <div className="shrink-0 p-6 bg-gradient-to-t from-black via-black/90 to-transparent border-t border-white/5">
                    {voiceError && (
                        <motion.div initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }} className="max-w-4xl mx-auto mb-2 px-4 py-2 bg-red-500/10 border border-red-500/20 rounded-lg flex items-center gap-2 text-red-500 text-xs font-mono">
                            <AlertCircle className="w-3 h-3" />
                            <span>Siren Error: {voiceError}</span>
                        </motion.div>
                    )}
                    {inputMode === 'wakeword' && (
                        <motion.div
                            initial={{ opacity: 0, y: 6 }}
                            animate={{ opacity: 1, y: 0 }}
                            className="max-w-4xl mx-auto mb-2.5 px-3.5 py-2 rounded-xl bg-amber-500/10 border border-amber-400/25 flex items-center justify-between gap-3 text-xs font-mono"
                        >
                            <div className="flex items-center gap-2.5 min-w-0">
                                <span
                                    className={cn(
                                        'w-2 h-2 rounded-full shrink-0',
                                        passiveVoiceStatus?.state === 'capturing'
                                            ? 'bg-emerald-400 animate-ping'
                                            : passiveVoiceStatus?.state === 'followup'
                                                ? 'bg-aegis-cyan animate-pulse'
                                                : isWakewordListening
                                                    ? 'bg-amber-400 animate-pulse'
                                                    : 'bg-white/30',
                                    )}
                                />
                                <span className="truncate text-amber-100/90">
                                    {passiveVoiceStatus?.message
                                        ? passiveVoiceStatus.message
                                        : isWakewordListening
                                            ? t('passive_voice_banner', {
                                                phrase: wakePhrase?.trim() || (lang === 'en' ? `Hey ${agentName || 'Aegis'}` : `${agentName || 'Aegis'} escuchame`),
                                            })
                                            : t('passive_voice_starting')}
                                </span>
                            </div>
                            <button
                                type="button"
                                onClick={() => onSetInputMode('text')}
                                className="px-2 py-1 rounded-lg bg-white/5 hover:bg-white/10 text-white/60 hover:text-white text-[10px] shrink-0 transition-colors"
                            >
                                {t('passive_voice_stop')}
                            </button>
                        </motion.div>
                    )}
                    {pendingRetryPrompt && status !== 'thinking' && (
                        <motion.div
                            initial={{ opacity: 0, y: 8 }}
                            animate={{ opacity: 1, y: 0 }}
                            className="max-w-4xl mx-auto mb-2.5 px-3.5 py-2.5 bg-amber-500/10 border border-amber-400/25 rounded-xl flex flex-wrap items-center justify-between gap-2 text-xs font-mono"
                        >
                            <div className="flex items-center gap-2 min-w-0 flex-1 text-amber-200/90">
                                <RefreshCw className="w-3.5 h-3.5 text-amber-400 shrink-0" />
                                <span className="truncate">
                                    {t('composer_pending_msg')}: &ldquo;{pendingRetryPrompt.displayPrompt}&rdquo;
                                    {pendingRetryPrompt.retryAfterSecs ? ` · auto (${pendingRetryPrompt.retryAfterSecs}s)` : ''}
                                </span>
                            </div>
                            <div className="flex items-center gap-1.5 shrink-0">
                                <button
                                    type="button"
                                    onClick={() => onRetryPendingMessage(selectedModelId)}
                                    className="px-2.5 py-1 rounded-lg bg-aegis-cyan/20 hover:bg-aegis-cyan/30 text-aegis-cyan border border-aegis-cyan/30 transition-colors"
                                >
                                    {t('composer_retry_now')}
                                </button>
                                {selectedModelId !== null && (
                                    <button
                                        type="button"
                                        onClick={() => {
                                            onSelectModel(null);
                                            onRetryPendingMessage(null);
                                        }}
                                        className="px-2.5 py-1 rounded-lg bg-white/5 hover:bg-white/10 text-white/80 border border-white/10 transition-colors"
                                    >
                                        {t('composer_use_auto')}
                                    </button>
                                )}
                                <button
                                    type="button"
                                    onClick={onDismissPendingRetry}
                                    className="p-1 rounded-lg text-white/40 hover:text-white hover:bg-white/10 transition-colors"
                                    title={t('composer_dismiss')}
                                >
                                    <X className="w-3.5 h-3.5" />
                                </button>
                            </div>
                        </motion.div>
                    )}
                    <BrowserLivePill />
                    <div className={cn("mx-auto relative transition-all duration-200", isLongInput ? "max-w-5xl" : "max-w-4xl")}>
                        {pendingImages.length > 0 && (
                            <div className="mb-2 flex flex-wrap gap-2 px-1">
                                {pendingImages.map((img, idx) => (
                                    <div key={`pending-img-${idx}`} className="relative group">
                                        <img
                                            src={img.previewUrl || `data:${img.mime_type};base64,${img.data_base64}`}
                                            alt={`Vista previa ${idx + 1}`}
                                            className="h-16 w-16 rounded-lg object-cover border border-aegis-cyan/40 bg-black/50"
                                        />
                                        <button
                                            type="button"
                                            onClick={() => onSetPendingImages((prev) => prev.filter((_, i) => i !== idx))}
                                            className="absolute -top-1.5 -right-1.5 w-5 h-5 rounded-full bg-black border border-white/20 text-white/80 hover:text-white flex items-center justify-center text-[10px]"
                                            title="Quitar imagen"
                                        >
                                            <X className="w-3 h-3" />
                                        </button>
                                    </div>
                                ))}
                            </div>
                        )}
                        {pendingFiles.length > 0 && (
                            <div className="mb-2 flex flex-wrap gap-2 px-1">
                                {pendingFiles.map((f, idx) => (
                                    <div
                                        key={`pending-file-${idx}-${f.filename}`}
                                        className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg bg-aegis-cyan/10 border border-aegis-cyan/30 text-[11px] font-mono text-white/90"
                                    >
                                        <FileText className="w-3.5 h-3.5 text-aegis-cyan shrink-0" />
                                        <span className="max-w-[180px] truncate">{f.filename}</span>
                                        <span className="text-[10px] text-white/50">
                                            {f.charCount > 0
                                                ? `${f.charCount >= 1000 ? `${(f.charCount / 1000).toFixed(1)}k` : f.charCount} chars`
                                                : 'workspace'}
                                        </span>
                                        <button
                                            type="button"
                                            onClick={() => onRemovePendingFile(idx)}
                                            className="p-0.5 rounded hover:bg-white/10 text-white/50 hover:text-white"
                                            title={t('composer_dismiss')}
                                        >
                                            <X className="w-3 h-3" />
                                        </button>
                                    </div>
                                ))}
                            </div>
                        )}
                        {onSelectTaskType && (
                            <div className="mb-2 flex flex-wrap items-center gap-1.5 px-1">
                                {agentModes.map((mode) => {
                                    const active = taskType === mode.id;
                                    return (
                                        <button
                                            key={mode.id}
                                            type="button"
                                            onClick={() => onSelectTaskType(mode.id)}
                                            className={cn(
                                                'px-2.5 py-1 rounded-full text-[10px] font-mono border transition-colors',
                                                active
                                                    ? 'bg-aegis-cyan/15 text-aegis-cyan border-aegis-cyan/40'
                                                    : 'bg-white/[0.03] text-white/45 border-white/10 hover:text-white/80 hover:border-white/25',
                                            )}
                                        >
                                            {lang === 'en' ? mode.labelEn : mode.labelEs}
                                        </button>
                                    );
                                })}
                                <span className="ml-auto hidden sm:inline text-[9px] font-mono text-white/25">
                                    Ctrl+K
                                </span>
                            </div>
                        )}
                        <div className={cn(
                            "glass rounded-xl border border-white/10 flex p-2 gap-2 focus-within:border-aegis-cyan/30 transition-all shadow-2xl",
                            isLongInput ? "flex-col items-stretch" : "flex-col sm:flex-row items-stretch sm:items-end"
                        )}>
                            <textarea
                                ref={textareaRef}
                                value={input}
                                onChange={(e) => onChangeInput(e.target.value)}
                                onKeyDown={onKeyPress}
                                onPaste={(e) => { void onPaste(e); }}
                                placeholder={t('composer_placeholder')}
                                className="w-full bg-transparent border-none focus:ring-0 focus:outline-none text-sm py-2 px-3 resize-none max-h-[280px] min-h-[44px] overflow-y-auto leading-relaxed font-mono placeholder:text-white/20"
                                rows={1}
                            />
                            {onSelectTaskType && (
                            <div className="mb-2 flex flex-wrap items-center gap-1.5 px-1">
                                {agentModes.map((mode) => {
                                    const active = taskType === mode.id;
                                    return (
                                        <button
                                            key={mode.id}
                                            type="button"
                                            onClick={() => onSelectTaskType(mode.id)}
                                            className={cn(
                                                'px-2.5 py-1 rounded-full text-[10px] font-mono border transition-colors',
                                                active
                                                    ? 'bg-aegis-cyan/15 text-aegis-cyan border-aegis-cyan/40'
                                                    : 'bg-white/[0.03] text-white/45 border-white/10 hover:text-white/80 hover:border-white/25',
                                            )}
                                        >
                                            {lang === 'en' ? mode.labelEn : mode.labelEs}
                                        </button>
                                    );
                                })}
                                <span className="ml-auto hidden sm:inline text-[9px] font-mono text-white/25">
                                    Ctrl+K
                                </span>
                            </div>
                        )}
                        <div className={cn(
                                "flex flex-wrap items-center justify-end gap-1.5 px-2 pb-1",
                                isLongInput
                                    ? "border-t border-white/5 pt-1.5 sm:gap-2"
                                    : "sm:pb-0 sm:px-0 sm:flex-nowrap sm:gap-2"
                            )}>
                                <input type="file" accept="image/png,image/jpeg,image/webp,image/gif" multiple className="hidden" ref={imageInputRef} onChange={(e) => { if (e.target.files) void onAddImageFiles(e.target.files); }} />
                                <button type="button" onClick={() => imageInputRef.current?.click()} disabled={pendingImages.length >= MAX_CHAT_IMAGES} className={cn("p-2 rounded-lg transition-all", pendingImages.length > 0 ? "bg-aegis-cyan/20 text-aegis-cyan" : "bg-white/5 text-white/40 hover:text-white hover:bg-white/10")} title={t('composer_attach_image')}>
                                    <ImageIcon className="w-5 h-5" />
                                </button>
                                <input type="file" className="hidden" ref={fileInputRef} onChange={(e) => { const f = e.target.files?.[0]; if (f) onFileUpload(f); }} />
                                <button onClick={() => fileInputRef.current?.click()} disabled={isUploading} className={cn("p-2 rounded-lg transition-all", isUploading ? "text-aegis-cyan animate-pulse" : "bg-white/5 text-white/40 hover:text-white hover:bg-white/10")} title={t('composer_attach_file')}>
                                    {isUploading ? <Loader2 className="w-5 h-5 animate-spin" /> : <Paperclip className="w-5 h-5" />}
                                </button>
                                <button
                                    onClick={onVoiceToggle}
                                    className={cn(
                                        "p-2 rounded-lg transition-all",
                                        voiceEnabled
                                            ? "bg-aegis-cyan/20 text-aegis-cyan hover:bg-aegis-cyan/30 shadow-[0_0_10px_rgba(0,242,254,0.2)]"
                                            : "bg-white/5 text-white/40 hover:text-white hover:bg-white/10"
                                    )}
                                    title={voiceEnabled ? t('composer_voice_on') : t('composer_voice_off')}
                                >
                                    {voiceEnabled ? <Volume2 className="w-5 h-5" /> : <VolumeX className="w-5 h-5" />}
                                </button>
                                <button
                                    onClick={onToggleMic}
                                    className={cn(
                                        "p-2 rounded-lg transition-all",
                                        status === 'listening'    && "bg-green-500 text-white animate-pulse shadow-[0_0_15px_rgba(34,197,94,0.5)]",
                                        status === 'transcribing' && "bg-yellow-500 text-black",
                                        isRecording && status !== 'listening' && status !== 'transcribing' && "bg-red-500/20 text-red-400",
                                        !isRecording && status !== 'listening' && status !== 'transcribing' && "bg-white/5 text-white/40 hover:text-white hover:bg-white/10"
                                    )}
                                    title={isRecording ? t('composer_mic_stop') : t('composer_mic_start')}
                                >
                                    {status === 'transcribing'
                                        ? <Loader2 className="w-5 h-5 animate-spin" />
                                        : isRecording
                                            ? <MicOff className="w-5 h-5" />
                                            : <Mic className="w-5 h-5" />
                                    }
                                </button>
                                <button
                                    type="button"
                                    onClick={() => onSetInputMode(inputMode === 'wakeword' ? 'text' : 'wakeword')}
                                    className={cn(
                                        "p-2 rounded-lg transition-all relative",
                                        inputMode === 'wakeword'
                                            ? "bg-amber-400/20 text-amber-300 border border-amber-400/40 shadow-[0_0_12px_rgba(251,191,36,0.2)]"
                                            : "bg-white/5 text-white/40 hover:text-amber-300 hover:bg-amber-400/10"
                                    )}
                                    title={inputMode === 'wakeword'
                                        ? t('passive_voice_disable_title')
                                        : t('passive_voice_enable_title', {
                                            phrase: wakePhrase?.trim() || (lang === 'en' ? `Hey ${agentName || 'Aegis'}` : `${agentName || 'Aegis'} escuchame`),
                                        })}
                                >
                                    <Radio className={cn("w-5 h-5", isWakewordListening && inputMode === 'wakeword' && "animate-pulse")} />
                                    {inputMode === 'wakeword' && isWakewordListening && (
                                        <span className="absolute top-1 right-1 w-1.5 h-1.5 rounded-full bg-amber-400 animate-ping" />
                                    )}
                                </button>
                                {/* CORE-300: model selector */}
                                <div className="relative shrink-0" ref={modelPickerRef}>
                                    <button
                                        onClick={() => setShowModelPicker(v => !v)}
                                        className={cn(
                                            "flex items-center gap-1 px-2 py-1.5 rounded-lg transition-all text-[10px] font-mono max-w-[160px]",
                                            selectedModelId
                                                ? "bg-aegis-cyan/10 text-aegis-cyan border border-aegis-cyan/20"
                                                : "bg-white/5 text-white/40 hover:text-aegis-cyan hover:bg-aegis-cyan/10"
                                        )}
                                        title={t('composer_select_model')}
                                    >
                                        <span className="truncate">
                                            {selectedModelId
                                                ? (availableModels.find(m => m.model_id === selectedModelId)?.display_name
                                                    || selectedModelId.split('/').slice(-1)[0])
                                                : '⚡ Auto'}
                                        </span>
                                        <ChevronDown className="w-3 h-3 flex-shrink-0 opacity-60" />
                                    </button>
                                    {showModelPicker && (
                                        <div className="absolute bottom-full right-0 mb-2 w-64 bg-[#0d1117] border border-white/10 rounded-xl shadow-2xl overflow-hidden z-50">
                                            <div className="max-h-72 overflow-y-auto">
                                                <button
                                                    onClick={() => handlePickModel(null)}
                                                    className="w-full flex items-center justify-between px-3 py-2.5 text-[10px] font-mono hover:bg-white/5 transition-colors"
                                                >
                                                    <span className="text-aegis-cyan font-bold">⚡ Auto (CMR)</span>
                                                    {selectedModelId === null && <Check className="w-3 h-3 text-aegis-cyan" />}
                                                </button>
                                                {availableModels.length > 0 && (
                                                    <>
                                                        <div className="border-t border-white/10" />
                                                        {Object.entries(
                                                            availableModels.reduce<Record<string, CatalogModel[]>>((acc, m) => {
                                                                (acc[m.provider] = acc[m.provider] || []).push(m);
                                                                return acc;
                                                            }, {})
                                                        ).map(([provider, providerModels]) => (
                                                            <div key={provider}>
                                                                <div className="px-3 py-1.5 text-[9px] font-mono text-white/30 uppercase tracking-widest bg-white/2">
                                                                    {provider}
                                                                </div>
                                                                {providerModels.map(m => (
                                                                    <button
                                                                        key={m.model_id}
                                                                        onClick={() => handlePickModel(m.model_id)}
                                                                        className="w-full flex items-center justify-between px-3 py-2 text-[10px] font-mono hover:bg-white/5 transition-colors"
                                                                    >
                                                                        <span className="text-white/70 truncate flex-1 text-left">
                                                                            {m.display_name || m.model_id.split('/').slice(-1)[0] || m.model_id}
                                                                            {m.cost_input_per_mtok === 0 && (
                                                                                <span className="ml-1 text-green-400/60">(free)</span>
                                                                            )}
                                                                        </span>
                                                                        {selectedModelId === m.model_id && (
                                                                            <Check className="w-3 h-3 text-aegis-cyan flex-shrink-0 ml-1" />
                                                                        )}
                                                                    </button>
                                                                ))}
                                                            </div>
                                                        ))}
                                                    </>
                                                )}
                                            </div>
                                        </div>
                                    )}
                                </div>
                                {status === 'thinking' ? (
                                    <>
                                        {input.trim().length > 0 && (
                                            <button
                                                type="button"
                                                onClick={onSend}
                                                className="p-2 rounded-lg transition-all bg-aegis-cyan text-black hover:scale-105"
                                                title={lang === 'en' ? 'Interrupt & redirect' : 'Interrumpir y redirigir'}
                                                aria-label={lang === 'en' ? 'Interrupt and redirect' : 'Interrumpir y redirigir'}
                                            >
                                                <Send className="w-5 h-5" />
                                            </button>
                                        )}
                                        <button
                                            type="button"
                                            onClick={onStop}
                                            className="p-2 rounded-lg transition-all bg-red-500/20 text-red-400 border border-red-500/30 hover:bg-red-500/30 hover:text-red-300"
                                            title={lang === 'en' ? 'Stop generation' : 'Detener generación'}
                                            aria-label={lang === 'en' ? 'Stop generation' : 'Detener generación'}
                                        >
                                            <Square className="w-4 h-4 fill-current" />
                                        </button>
                                    </>
                                ) : (
                                    <button onClick={onSend} disabled={!input.trim() && pendingImages.length === 0 && pendingFiles.length === 0} className={cn("p-2 rounded-lg transition-all", (input.trim() || pendingImages.length > 0 || pendingFiles.length > 0) ? "bg-aegis-cyan text-black hover:scale-105" : "bg-white/5 text-white/20")}>
                                        <Send className="w-5 h-5" />
                                    </button>
                                )}
                            </div>
                        </div>
                    </div>
                </div>
    );
};
