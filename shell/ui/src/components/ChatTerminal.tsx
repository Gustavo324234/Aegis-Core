import React, { useRef, useEffect, useLayoutEffect, useState, useCallback, Suspense, lazy } from 'react';
import ReactMarkdown, { type Components } from 'react-markdown';
import remarkGfm from 'remark-gfm';
import { motion, AnimatePresence } from 'framer-motion';
import { Send, Settings, AlertCircle, Mic, MicOff, Radio, Paperclip, Image as ImageIcon, Loader2, LogOut, LayoutDashboard, Volume2, VolumeX, ChevronDown, Check, X, Eraser, ArrowUp, History, RefreshCw, Globe } from 'lucide-react';
import { useShallow } from 'zustand/react/shallow';
import { ProactiveTray } from './proactive/ProactiveTray';
import { BrowserLivePill } from './browser/BrowserLivePill';
import { useAegisStore, Message } from '../store/useAegisStore';
import type { ChatImageAttachment } from '../store/types';
import type { PassiveVoiceEventDetail } from '../store/slices/sirenSlice';
import { AgentBadge } from './AgentBadge';
import { getLanguage, useTranslation } from '../i18n';
import { isPureThanks, THANKS_REPLIES_EN, THANKS_REPLIES_ES } from '../utils/thanksReply';
import { clsx, type ClassValue } from 'clsx';
import { twMerge } from 'tailwind-merge';
import { AssistantAvatar } from './AssistantAvatar';
import { loadVoicePrefs } from '../audio/naturalVoice';
import { extractVideoCardsFromMessage } from '../utils/videoCards';

const SettingsPanel = lazy(() => import('./SettingsPanel'));
const MusicPlayer = lazy(() => import('./MusicPlayer'));
const AgentActivityPanel = lazy(() =>
    import('./AgentActivityPanel').then((m) => ({ default: m.AgentActivityPanel })),
);
const ModulesAppHub = lazy(() => import('./ModulesAppHub'));
const ChatVideoResultCard = lazy(() =>
    import('./video_studio/ChatVideoResultCard').then((m) => ({ default: m.ChatVideoResultCard })),
);
const IntegratedBrowserPanel = lazy(() =>
    import('./browser/IntegratedBrowserPanel').then((m) => ({ default: m.IntegratedBrowserPanel })),
);

function renderTextWithLineBreaks(node: React.ReactNode): React.ReactNode {
    if (typeof node === 'string') {
        if (!/<br\s*\/?>/i.test(node)) return node;
        const parts = node.split(/<br\s*\/?>/gi);
        return parts.map((part, idx) => (
            <React.Fragment key={idx}>
                {part}
                {idx < parts.length - 1 && <br />}
            </React.Fragment>
        ));
    }
    if (Array.isArray(node)) {
        return node.map((child, idx) => (
            <React.Fragment key={idx}>{renderTextWithLineBreaks(child)}</React.Fragment>
        ));
    }
    if (React.isValidElement<{ children?: React.ReactNode }>(node) && node.props?.children != null) {
        if (node.type === 'code' || node.type === 'pre') {
            return node;
        }
        return React.cloneElement(node, undefined, renderTextWithLineBreaks(node.props.children));
    }
    return node;
}

const MARKDOWN_COMPONENTS: Components = {
    table: ({ children }) => (
        <div className="my-2.5 w-full overflow-x-auto rounded-xl border border-white/15 bg-black/40">
            <table className="w-full border-collapse text-left text-xs leading-relaxed">
                {children}
            </table>
        </div>
    ),
    thead: ({ children }) => (
        <thead className="bg-white/10 text-aegis-cyan font-semibold uppercase tracking-wider text-[11px]">
            {children}
        </thead>
    ),
    tbody: ({ children }) => (
        <tbody className="divide-y divide-white/10">{children}</tbody>
    ),
    tr: ({ children }) => (
        <tr className="transition-colors hover:bg-white/[0.04]">{children}</tr>
    ),
    th: ({ children, style }) => (
        <th style={style} className="border-b border-white/15 px-3 py-2 font-mono whitespace-nowrap">
            {renderTextWithLineBreaks(children)}
        </th>
    ),
    td: ({ children, style }) => (
        <td style={style} className="px-3 py-2 align-top text-white/85">
            {renderTextWithLineBreaks(children)}
        </td>
    ),
    p: ({ children }) => (
        <p className="my-1.5 leading-relaxed first:mt-0 last:mb-0">
            {renderTextWithLineBreaks(children)}
        </p>
    ),
    ul: ({ children }) => (
        <ul className="my-2 list-disc pl-5 space-y-1 text-white/90">{children}</ul>
    ),
    ol: ({ children }) => (
        <ol className="my-2 list-decimal pl-5 space-y-1 text-white/90">{children}</ol>
    ),
    li: ({ children }) => (
        <li className="leading-relaxed">{renderTextWithLineBreaks(children)}</li>
    ),
    blockquote: ({ children }) => (
        <blockquote className="my-2 border-l-2 border-aegis-cyan/60 bg-aegis-cyan/5 pl-3 pr-2 py-1.5 rounded-r-lg text-white/80 italic">
            {renderTextWithLineBreaks(children)}
        </blockquote>
    ),
    h1: ({ children }) => (
        <h1 className="mt-3 mb-1.5 text-base font-bold text-white first:mt-0">{children}</h1>
    ),
    h2: ({ children }) => (
        <h2 className="mt-2.5 mb-1.5 text-sm font-bold text-aegis-cyan first:mt-0">{children}</h2>
    ),
    h3: ({ children }) => (
        <h3 className="mt-2 mb-1 text-xs font-bold uppercase tracking-wider text-white/90 first:mt-0">{children}</h3>
    ),
    hr: () => <hr className="my-3 border-white/10" />,
    a: ({ href, children }) => (
        <a
            href={href}
            target="_blank"
            rel="noopener noreferrer"
            className="text-aegis-cyan underline decoration-aegis-cyan/40 underline-offset-2 hover:decoration-aegis-cyan"
        >
            {children}
        </a>
    ),
    code: ({ className, children, ...props }) => {
        const isBlock = Boolean(className?.includes('language-'));
        if (isBlock) {
            return (
                <code className={`font-mono text-xs text-white/90 ${className ?? ''}`} {...props}>
                    {children}
                </code>
            );
        }
        return (
            <code
                className="rounded bg-aegis-cyan/10 px-1.5 py-0.5 font-mono text-[12px] text-aegis-cyan"
                {...props}
            >
                {children}
            </code>
        );
    },
    pre: ({ children }) => (
        <pre className="my-2 overflow-x-auto rounded-lg border border-white/10 bg-black/50 p-3 font-mono text-xs leading-relaxed [&_code]:bg-transparent [&_code]:p-0 [&_code]:text-white/90">
            {children}
        </pre>
    ),
};

function cn(...inputs: ClassValue[]) {
    return twMerge(clsx(inputs));
}

interface CatalogModel {
    model_id: string;
    provider: string;
    display_name?: string;
    cost_input_per_mtok: number;
}

const StatusBadge: React.FC<{ status: string }> = ({ status }) => {
    const lastError = useAegisStore((s) => s.lastError);
    const config: Record<string, { color: string, label: string }> = {
        idle: { color: 'bg-green-500', label: 'En línea' },
        thinking: { color: 'bg-aegis-purple animate-pulse shadow-[0_0_8px_rgba(191,0,255,0.6)]', label: 'Pensando...' },
        executing_syscall: { color: 'bg-aegis-cyan animate-pulse', label: 'Ejecutando acción...' },
        disconnected: { color: 'bg-red-500', label: 'Desconectado' },
        connecting: { color: 'bg-yellow-500 animate-bounce', label: 'Conectando...' },
        error: { color: 'bg-red-600 shadow-[0_0_10px_rgba(255,0,0,0.5)]', label: lastError || 'Error de conexión' },
        listening: { color: 'bg-blue-500 animate-pulse shadow-[0_0_10px_rgba(59,130,246,0.8)]', label: 'Listening' },
        transcribing: { color: 'bg-pink-500 animate-pulse shadow-[0_0_10px_rgba(236,72,153,0.8)]', label: 'Transcribing' },
    };
    const current = config[status] || config.disconnected;
    return (
        <div className="flex items-center gap-2 group cursor-help" title={lastError || undefined}>
            <div className={cn("w-2 h-2 rounded-full", current.color)} />
            <span className={cn("text-[9px] font-bold font-mono uppercase tracking-tighter transition-all group-hover:text-white", status === 'error' ? "text-red-400" : "text-white/50")}>
                {current.label}
            </span>
        </div>
    );
};

const MAX_CHAT_IMAGE_SIDE = 1568;
const MAX_CHAT_IMAGES = 4;

async function resizeImageToAttachment(file: File): Promise<ChatImageAttachment> {
    const dataUrl = await new Promise<string>((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(String(reader.result || ''));
        reader.onerror = () => reject(new Error('No se pudo leer la imagen'));
        reader.readAsDataURL(file);
    });

    if (file.type === 'image/gif') {
        const commaIdx = dataUrl.indexOf(',');
        const b64 = commaIdx >= 0 ? dataUrl.slice(commaIdx + 1) : dataUrl;
        return { mime_type: 'image/gif', data_base64: b64, previewUrl: dataUrl };
    }

    const img = await new Promise<HTMLImageElement>((resolve, reject) => {
        const el = new Image();
        el.onload = () => resolve(el);
        el.onerror = () => reject(new Error('Imagen inválida'));
        el.src = dataUrl;
    });

    const maxDim = Math.max(img.width, img.height);
    const scale = maxDim > MAX_CHAT_IMAGE_SIDE ? MAX_CHAT_IMAGE_SIDE / maxDim : 1;
    const width = Math.max(1, Math.round(img.width * scale));
    const height = Math.max(1, Math.round(img.height * scale));

    const canvas = document.createElement('canvas');
    canvas.width = width;
    canvas.height = height;
    const ctx = canvas.getContext('2d');
    if (!ctx) {
        const commaIdx = dataUrl.indexOf(',');
        return {
            mime_type: file.type || 'image/png',
            data_base64: commaIdx >= 0 ? dataUrl.slice(commaIdx + 1) : dataUrl,
            previewUrl: dataUrl,
        };
    }
    ctx.drawImage(img, 0, 0, width, height);
    const outMime = file.type === 'image/png' ? 'image/png' : 'image/jpeg';
    const outDataUrl = canvas.toDataURL(outMime, 0.88);
    const commaIdx = outDataUrl.indexOf(',');
    return {
        mime_type: outMime,
        data_base64: commaIdx >= 0 ? outDataUrl.slice(commaIdx + 1) : outDataUrl,
        previewUrl: outDataUrl,
    };
}

const MessageItem: React.FC<{
    message: Message;
    tenantId?: string | null;
    sessionKey?: string | null;
    agentName?: string | null;
    avatarId?: string;
    customAvatarUrl?: string;
    skipInitialAnim?: boolean;
    onOpenVideoStudio?: (projectId: string) => void;
}> = ({ message, tenantId, sessionKey, agentName, avatarId, customAvatarUrl, skipInitialAnim, onOpenVideoStudio }) => {
    const isAssistant = message.role === 'assistant';
    const isUser = message.role === 'user';
    const isSystem = message.role === 'system';
    const rawContent = typeof message.content === 'string' ? message.content : String(message.content ?? '');
    const { cleanContent, videoProjectIds } =
        message.type === 'thought'
            ? { cleanContent: rawContent, videoProjectIds: [] as string[] }
            : extractVideoCardsFromMessage(rawContent, isAssistant);
    const isWideMessage = cleanContent.length > 280 || videoProjectIds.length > 0;

    return (
        <motion.div
            initial={skipInitialAnim ? false : { opacity: 0, x: isUser ? 10 : -10, y: 5 }}
            animate={{ opacity: 1, x: 0, y: 0 }}
            className={cn("flex w-full gap-3 px-2", isUser ? "justify-end" : "justify-start")}
        >
            {isAssistant && (
                <div className="mt-5">
                    <AssistantAvatar avatarId={avatarId} customAvatarUrl={customAvatarUrl} size="sm" />
                </div>
            )}
            <div className={cn(
                "min-w-0 flex flex-col gap-1.5",
                isWideMessage ? "max-w-[95%] sm:max-w-[90%]" : "max-w-[85%]",
                isUser ? "items-end" : "items-start"
            )}>
                <div className="flex items-center gap-2 px-1">
                    {isUser && <span className="text-[10px] font-mono text-white/40 uppercase">{tenantId || "Vos"}</span>}
                    {isAssistant && <span className="text-[10px] font-mono text-aegis-cyan/80 font-bold uppercase">{agentName || "Aegis"}</span>}
                    {isSystem && <span className="text-[10px] font-mono text-aegis-purple/60 uppercase">System log</span>}
                </div>
                <div className={cn(
                    "max-w-full rounded-2xl px-4 py-3 text-sm transition-all shadow-lg",
                    isUser && "bg-aegis-cyan/10 border border-aegis-cyan/20 text-white rounded-tr-none",
                    isAssistant && message.type === 'text' && "bg-white/5 border border-white/10 text-white/90 rounded-tl-none",
                    isAssistant && message.type === 'thought' && "bg-aegis-purple/5 border border-aegis-purple/10 text-aegis-purple/60 text-xs italic font-mono rounded-tl-none",
                    isSystem && "bg-black/50 border border-aegis-cyan/40 text-aegis-cyan flex items-center gap-3",
                    message.type === 'error' && "bg-red-500/10 border border-red-500/30 text-red-500 italic"
                )}>
                    {isSystem && <Settings className="w-4 h-4" />}
                    {message.type === 'error' && <AlertCircle className="w-4 h-4 inline-block mr-2" />}
                    <div className="min-w-0 w-full text-sm">
                        {message.images && message.images.length > 0 && (
                            <div className="flex flex-wrap gap-2 mb-2">
                                {message.images.map((img, i) => (
                                    <img
                                        key={`${message.id}-img-${i}`}
                                        src={img.previewUrl || `data:${img.mime_type};base64,${img.data_base64}`}
                                        alt={`Adjunto ${i + 1}`}
                                        className="max-h-48 max-w-full rounded-lg border border-white/15 object-contain bg-black/30"
                                    />
                                ))}
                            </div>
                        )}
                        {message.type === 'thought' ? (
                            <p>{cleanContent}</p>
                        ) : (
                            <ReactMarkdown remarkPlugins={[remarkGfm]} components={MARKDOWN_COMPONENTS}>{cleanContent}</ReactMarkdown>
                        )}
                        {videoProjectIds.map((pid) => (
                            <Suspense key={pid} fallback={null}>
                                <ChatVideoResultCard
                                    projectId={pid}
                                    tenantId={tenantId ?? null}
                                    sessionKey={sessionKey ?? null}
                                    onOpenInStudio={onOpenVideoStudio}
                                />
                            </Suspense>
                        ))}
                    </div>
                </div>
                <span className="text-[9px] font-mono text-white/10 px-1 mt-0.5">
                    {new Date(message.timestamp).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' })}
                </span>
            </div>
        </motion.div>
    );
};

const HistoryLoadButton: React.FC<{
    variant: 'empty' | 'top';
    isLoading: boolean;
    remainingCount: number | null;
    onLoad: () => void;
}> = ({ variant, isLoading, remainingCount, onLoad }) => {
    const Icon = variant === 'empty' ? History : ArrowUp;
    const idleLabel = variant === 'empty'
        ? `Subí con la rueda o tocá para ver lo anterior (${remainingCount ?? 0})`
        : `Subí o tocá para cargar anteriores (${remainingCount ?? 0} guardados)`;

    return (
        <button
            onClick={onLoad}
            disabled={isLoading}
            className={cn(
                "inline-flex items-center gap-2 rounded-full border font-mono transition-all",
                variant === 'empty'
                    ? "px-4 py-2 bg-white/[0.04] hover:bg-aegis-cyan/10 border-white/10 hover:border-aegis-cyan/30 text-[11px] text-white/60 hover:text-aegis-cyan"
                    : "px-3.5 py-1.5 bg-white/[0.04] hover:bg-white/[0.08] border-white/10 text-[10px] text-white/50 hover:text-aegis-cyan"
            )}
        >
            {isLoading ? (
                <>
                    <Loader2 className="w-3.5 h-3.5 animate-spin text-aegis-cyan" />
                    <span>Cargando conversación anterior...</span>
                </>
            ) : (
                <>
                    <Icon className="w-3.5 h-3.5 text-aegis-cyan" />
                    <span>{idleLabel}</span>
                </>
            )}
        </button>
    );
};

const ChatTerminal: React.FC = () => {
    const { t, lang } = useTranslation();
    const {
        messages, sendMessage, status, isRecording, startSirenStream, stopSirenStream,
        tenantId, sessionKey, addSystemMessage, logout, fetchSirenConfig, lastRoutingInfo,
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
            status: s.status,
            isRecording: s.isRecording,
            startSirenStream: s.startSirenStream,
            stopSirenStream: s.stopSirenStream,
            tenantId: s.tenantId,
            sessionKey: s.sessionKey,
            addSystemMessage: s.addSystemMessage,
            logout: s.logout,
            fetchSirenConfig: s.fetchSirenConfig,
            lastRoutingInfo: s.lastRoutingInfo,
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
    const modelPickerRef = useRef<HTMLDivElement>(null);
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
    const [showModelPicker, setShowModelPicker] = useState(false);

    const handleSelectModel = (modelId: string | null) => {
        setSelectedModelId(modelId);
        setShowModelPicker(false);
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

    const handleSend = () => {
        if ((!input.trim() && pendingImages.length === 0) || useAegisStore.getState().status === 'thinking') return;

        // Atajo local: "gracias" suelto se responde al instante sin consumir tokens.
        // Si hay ANY pedido junto al agradecimiento, sigue por el flujo normal.
        if (pendingImages.length === 0 && isPureThanks(input)) {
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
        sendMessage(input.trim() || 'Analizá esta imagen.', selectedModelId, false, imgsToSend);
        setInput('');
        setPendingImages([]);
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
            if (status !== 'thinking') {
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
            addSystemMessage(t('file_injected_success', { name: file.name }));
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

                {/* Minimalist single header */}
                <header className="shrink-0 border-b border-white/5 flex items-center justify-between px-4 sm:px-6 bg-black/50 backdrop-blur-2xl z-50" style={{ height: '52px' }}>
                    <div className="flex items-center gap-3">
                        <button
                            onClick={() => setShowSettings(true)}
                            className="group flex items-center gap-2.5 px-2.5 py-1 rounded-full bg-white/[0.04] hover:bg-white/[0.08] border border-white/10 transition-all"
                            title={t('customize_assistant_hint')}
                        >
                            <AssistantAvatar
                                avatarId={avatarPrefs.avatarId}
                                customAvatarUrl={avatarPrefs.customAvatarUrl}
                                size="xs"
                            />
                            <span className="text-xs font-medium tracking-wide text-white/90 group-hover:text-aegis-cyan transition-colors">
                                {agentName || 'Aegis'}
                            </span>
                        </button>
                        <StatusBadge status={status} />
                    </div>

                    <div className="flex items-center gap-2">
                        <AgentBadge />
                        {messages.length > 0 && (
                            <button
                                onClick={() => { void clearChatView(); }}
                                className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg bg-white/[0.04] border border-white/10 text-[11px] font-mono text-white/65 hover:text-aegis-cyan hover:border-aegis-cyan/30 transition-all"
                                title={t('clear_view_hint')}
                            >
                                <Eraser className="w-3.5 h-3.5" />
                                <span className="hidden md:inline">{t('clear_view')}</span>
                            </button>
                        )}
                        <button
                            onClick={() => setBrowserPanelOpen(!browserPanelOpen)}
                            className={`flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg border text-xs font-medium transition-all ${
                                browserPanelOpen
                                    ? 'bg-aegis-cyan/20 border-aegis-cyan/45 text-aegis-cyan'
                                    : 'bg-white/[0.04] hover:bg-aegis-cyan/15 border-white/10 hover:border-aegis-cyan/35 text-white/75 hover:text-aegis-cyan'
                            }`}
                            title={t('browser_title')}
                        >
                            <Globe className="w-3.5 h-3.5" />
                            <span className="hidden md:inline">{t('browser_title')}</span>
                        </button>
                        <button
                            onClick={() => useAegisStore.getState().setCurrentView('dashboard')}
                            className="flex items-center gap-2 px-3 py-1.5 rounded-lg bg-white/[0.05] hover:bg-aegis-cyan/15 border border-white/10 hover:border-aegis-cyan/35 text-xs font-medium text-white/85 hover:text-aegis-cyan transition-all"
                            title={t('my_space_hint')}
                        >
                            <LayoutDashboard className="w-3.5 h-3.5 text-aegis-cyan" />
                            <span>{t('my_space')}</span>
                        </button>
                        <button
                            onClick={() => setShowSettings(true)}
                            className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg bg-white/[0.04] hover:bg-white/[0.09] border border-white/10 text-xs text-white/70 hover:text-white transition-all"
                            title={t('settings_panel')}
                        >
                            <Settings className="w-3.5 h-3.5" />
                            <span className="hidden sm:inline">{t('nav_settings')}</span>
                        </button>
                        <button
                            onClick={logout}
                            className="p-2 rounded-lg hover:bg-white/5 text-white/35 hover:text-red-400 transition-colors"
                            title={t('disconnect')}
                        >
                            <LogOut className="w-3.5 h-3.5" />
                        </button>
                    </div>
                </header>

                {/* Messages */}
                <main
                    ref={scrollRef}
                    onScroll={handleScroll}
                    onWheel={handleWheel}
                    onTouchStart={handleTouchStart}
                    onTouchEnd={handleTouchEnd}
                    style={{ flex: 1, overflowY: 'auto', minHeight: 0 }}
                    className="px-6 py-8 space-y-8 scrollbar-hide relative"
                >
                    <ProactiveTray compact />
                    {messages.length > 0 && hasMoreHistory && (
                        <div className="flex justify-center pb-2">
                            <HistoryLoadButton
                                variant="top"
                                isLoading={isLoadingHistory}
                                remainingCount={nextHistoryBeforeIndex}
                                onLoad={handleManualHistoryLoad}
                            />
                        </div>
                    )}
                    <AnimatePresence initial={false}>
                        {messages.length === 0 ? (
                            <motion.div
                                key="empty-clean-state"
                                initial={{ opacity: 0 }}
                                animate={{ opacity: 1 }}
                                className="h-full flex flex-col items-center justify-center gap-5 text-center px-4 max-w-xl mx-auto"
                            >
                                <AssistantAvatar
                                    avatarId={avatarPrefs.avatarId}
                                    customAvatarUrl={avatarPrefs.customAvatarUrl}
                                    size="lg"
                                />
                                <div className="space-y-1.5">
                                    <h2 className="text-lg sm:text-xl font-semibold text-white tracking-tight">
                                        {t('chat_greeting', { name: agentName || 'Aegis' })}
                                    </h2>
                                    <p className="text-xs text-white/45">
                                        {hasMoreHistory ? t('chat_clean_history_hint') : t('chat_empty_subtitle')}
                                    </p>
                                </div>
                                <div className="flex flex-wrap items-center justify-center gap-2 pt-1">
                                    {[
                                        t('starter_reminder'),
                                        t('starter_expense'),
                                        t('starter_ideas'),
                                    ].map((suggestion) => (
                                        <button
                                            key={suggestion}
                                            type="button"
                                            onClick={() => {
                                                setInput(suggestion);
                                                textareaRef.current?.focus();
                                            }}
                                            className="px-3 py-1.5 rounded-full bg-white/[0.04] hover:bg-aegis-cyan/10 border border-white/10 hover:border-aegis-cyan/30 text-xs text-white/70 hover:text-aegis-cyan transition-all"
                                        >
                                            {suggestion}
                                        </button>
                                    ))}
                                </div>
                                {hasMoreHistory && (
                                    <HistoryLoadButton
                                        variant="empty"
                                        isLoading={isLoadingHistory}
                                        remainingCount={nextHistoryBeforeIndex}
                                        onLoad={handleManualHistoryLoad}
                                    />
                                )}
                                <button
                                    onClick={() => { void setCleanOnOpen(!cleanOnOpen); }}
                                    className="text-[11px] font-mono text-white/30 hover:text-white/60 transition-colors"
                                    title="Define si al abrir Aegis la vista inicia limpia ocultando mensajes anteriores"
                                >
                                    {cleanOnOpen ? t('clean_open_on') : t('clean_open_off')}
                                </button>
                            </motion.div>
                        ) : (
                            messages.map((msg, idx) => {
                                const safeId =
                                    typeof msg.id === 'string' && msg.id.length > 0
                                        ? msg.id
                                        : `recovered-${idx}-${msg.timestamp ?? idx}`;
                                return (
                                    <MessageItem
                                        key={safeId}
                                        message={msg.id === safeId ? msg : { ...msg, id: safeId }}
                                        tenantId={tenantId}
                                        sessionKey={sessionKey}
                                        agentName={agentName}
                                        avatarId={avatarPrefs.avatarId}
                                        customAvatarUrl={avatarPrefs.customAvatarUrl}
                                        skipInitialAnim={safeId.startsWith('hist-')}
                                        onOpenVideoStudio={(pid) => {
                                            setModulesInitialView('aegis.domain.video');
                                            setTargetVideoProjectId(pid);
                                            setShowModulesHub(true);
                                        }}
                                    />
                                );
                            })
                        )}
                    </AnimatePresence>
                    <div className="h-12" />
                </main>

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

                {/* Input */}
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
                                onClick={() => setInputMode('text')}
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
                                    Mensaje pendiente: &ldquo;{pendingRetryPrompt.displayPrompt}&rdquo;
                                    {pendingRetryPrompt.retryAfterSecs ? ` · reintento auto (${pendingRetryPrompt.retryAfterSecs}s)` : ''}
                                </span>
                            </div>
                            <div className="flex items-center gap-1.5 shrink-0">
                                <button
                                    type="button"
                                    onClick={() => retryPendingMessage(selectedModelId)}
                                    className="px-2.5 py-1 rounded-lg bg-aegis-cyan/20 hover:bg-aegis-cyan/30 text-aegis-cyan border border-aegis-cyan/30 transition-colors"
                                >
                                    Reintentar ahora
                                </button>
                                {selectedModelId !== null && (
                                    <button
                                        type="button"
                                        onClick={() => {
                                            setSelectedModelId(null);
                                            retryPendingMessage(null);
                                        }}
                                        className="px-2.5 py-1 rounded-lg bg-white/5 hover:bg-white/10 text-white/80 border border-white/10 transition-colors"
                                    >
                                        Usar Auto
                                    </button>
                                )}
                                <button
                                    type="button"
                                    onClick={dismissPendingRetry}
                                    className="p-1 rounded-lg text-white/40 hover:text-white hover:bg-white/10 transition-colors"
                                    title="Descartar"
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
                                            onClick={() => setPendingImages((prev) => prev.filter((_, i) => i !== idx))}
                                            className="absolute -top-1.5 -right-1.5 w-5 h-5 rounded-full bg-black border border-white/20 text-white/80 hover:text-white flex items-center justify-center text-[10px]"
                                            title="Quitar imagen"
                                        >
                                            <X className="w-3 h-3" />
                                        </button>
                                    </div>
                                ))}
                            </div>
                        )}
                        <div className={cn(
                            "glass rounded-xl border border-white/10 flex p-2 gap-2 focus-within:border-aegis-cyan/30 transition-all shadow-2xl",
                            isLongInput ? "flex-col items-stretch" : "flex-col sm:flex-row items-stretch sm:items-end"
                        )}>
                            <textarea
                                ref={textareaRef}
                                value={input}
                                onChange={(e) => setInput(e.target.value)}
                                onKeyDown={handleKeyPress}
                                onPaste={(e) => { void handlePaste(e); }}
                                placeholder="Escribí, pegá una imagen o hablá con tu asistente..."
                                className="w-full bg-transparent border-none focus:ring-0 focus:outline-none text-sm py-2 px-3 resize-none max-h-[280px] min-h-[44px] overflow-y-auto leading-relaxed font-mono placeholder:text-white/20"
                                rows={1}
                            />
                            <div className={cn(
                                "flex flex-wrap items-center justify-end gap-1.5 px-2 pb-1",
                                isLongInput
                                    ? "border-t border-white/5 pt-1.5 sm:gap-2"
                                    : "sm:pb-0 sm:px-0 sm:flex-nowrap sm:gap-2"
                            )}>
                                <input type="file" accept="image/png,image/jpeg,image/webp,image/gif" multiple className="hidden" ref={imageInputRef} onChange={(e) => { if (e.target.files) void addImageFiles(e.target.files); }} />
                                <button type="button" onClick={() => imageInputRef.current?.click()} disabled={pendingImages.length >= MAX_CHAT_IMAGES} className={cn("p-2 rounded-lg transition-all", pendingImages.length > 0 ? "bg-aegis-cyan/20 text-aegis-cyan" : "bg-white/5 text-white/40 hover:text-white hover:bg-white/10")} title="Adjuntar imagen (o Ctrl+V)">
                                    <ImageIcon className="w-5 h-5" />
                                </button>
                                <input type="file" className="hidden" ref={fileInputRef} onChange={(e) => { const f = e.target.files?.[0]; if (f) handleFileUpload(f); }} />
                                <button onClick={() => fileInputRef.current?.click()} disabled={isUploading} className={cn("p-2 rounded-lg transition-all", isUploading ? "text-aegis-cyan animate-pulse" : "bg-white/5 text-white/40 hover:text-white hover:bg-white/10")} title="Adjuntar archivo">
                                    {isUploading ? <Loader2 className="w-5 h-5 animate-spin" /> : <Paperclip className="w-5 h-5" />}
                                </button>
                                <button
                                    onClick={handleVoiceToggle}
                                    className={cn(
                                        "p-2 rounded-lg transition-all",
                                        voiceEnabled
                                            ? "bg-aegis-cyan/20 text-aegis-cyan hover:bg-aegis-cyan/30 shadow-[0_0_10px_rgba(0,242,254,0.2)]"
                                            : "bg-white/5 text-white/40 hover:text-white hover:bg-white/10"
                                    )}
                                    title={voiceEnabled ? "Voz del asistente activada (click para silenciar)" : "Activar voz natural del asistente"}
                                >
                                    {voiceEnabled ? <Volume2 className="w-5 h-5" /> : <VolumeX className="w-5 h-5" />}
                                </button>
                                <button
                                    onClick={handleToggleMic}
                                    className={cn(
                                        "p-2 rounded-lg transition-all",
                                        status === 'listening'    && "bg-green-500 text-white animate-pulse shadow-[0_0_15px_rgba(34,197,94,0.5)]",
                                        status === 'transcribing' && "bg-yellow-500 text-black",
                                        isRecording && status !== 'listening' && status !== 'transcribing' && "bg-red-500/20 text-red-400",
                                        !isRecording && status !== 'listening' && status !== 'transcribing' && "bg-white/5 text-white/40 hover:text-white hover:bg-white/10"
                                    )}
                                    title={isRecording ? "Detener micrófono" : "Hablar por micrófono"}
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
                                    onClick={() => setInputMode(inputMode === 'wakeword' ? 'text' : 'wakeword')}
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
                                        title="Seleccionar modelo"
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
                                                    onClick={() => handleSelectModel(null)}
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
                                                                        onClick={() => handleSelectModel(m.model_id)}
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
                                <button onClick={handleSend} disabled={(!input.trim() && pendingImages.length === 0) || status === 'thinking'} className={cn("p-2 rounded-lg transition-all", (input.trim() || pendingImages.length > 0) ? "bg-aegis-cyan text-black hover:scale-105" : "bg-white/5 text-white/20")}>
                                    <Send className="w-5 h-5" />
                                </button>
                            </div>
                        </div>
                    </div>
                </div>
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
