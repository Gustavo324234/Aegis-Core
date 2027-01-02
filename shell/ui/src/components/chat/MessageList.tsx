import React, { Suspense, lazy, useState } from 'react';
import ReactMarkdown, { type Components } from 'react-markdown';
import remarkGfm from 'remark-gfm';
import { motion, AnimatePresence } from 'framer-motion';
import { Settings, AlertCircle, Loader2, ArrowUp, History, Copy, Check, Download, Eye, ThumbsUp, ThumbsDown, BookmarkPlus, X } from 'lucide-react';
import { CodePreviewDrawer } from './CodePreviewDrawer';
import { Message } from '../../store/useAegisStore';
import { useTranslation } from '../../i18n';
import { AssistantAvatar } from '../AssistantAvatar';
import { extractVideoCardsFromMessage } from '../../utils/videoCards';
import { isSafeMarkdownHref } from '../../utils/safeUrl';
import {
    extractFollowupsFromMessage,
    extractProjectOptionsFromMessage,
} from '../../utils/chatCards';
import { ProactiveTray } from '../proactive/ProactiveTray';
import { MissionControlCard } from './MissionControlCard';
import { ProjectOptionsCard } from './ProjectOptionsCard';
import { FollowupChips } from './FollowupChips';
import { cn } from './chatUtils';

const ChatVideoResultCard = lazy(() =>
    import('../video_studio/ChatVideoResultCard').then((m) => ({ default: m.ChatVideoResultCard })),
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
    a: ({ href, children }) => {
        const safeHref = isSafeMarkdownHref(href);
        if (!safeHref) {
            return <span className="text-white/70">{children}</span>;
        }
        return (
            <a
                href={safeHref}
                target="_blank"
                rel="noopener noreferrer"
                className="text-aegis-cyan underline decoration-aegis-cyan/40 underline-offset-2 hover:decoration-aegis-cyan"
            >
                {children}
            </a>
        );
    },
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


const CodeBlockToolbar: React.FC<{
    code: string;
    language: string;
    onPreview?: (code: string, lang: 'html' | 'svg' | 'mermaid') => void;
}> = ({ code, language, onPreview }) => {
    const [copied, setCopied] = useState(false);
    const lowerLang = language.toLowerCase();
    const canPreview =
        (lowerLang === 'html' || lowerLang === 'svg' || lowerLang === 'mermaid') && Boolean(onPreview);

    const handleCopy = async () => {
        try {
            await navigator.clipboard.writeText(code);
            setCopied(true);
            setTimeout(() => setCopied(false), 1500);
        } catch {
            // Ignore clipboard errors.
        }
    };

    const handleDownload = () => {
        const ext = lowerLang || 'txt';
        const blob = new Blob([code], { type: 'text/plain;charset=utf-8' });
        const url = URL.createObjectURL(blob);
        const a = document.createElement('a');
        a.href = url;
        a.download = `snippet.${ext}`;
        a.click();
        URL.revokeObjectURL(url);
    };

    return (
        <div className="flex items-center justify-between border-b border-white/10 bg-white/[0.03] px-3 py-1.5 font-mono text-[10px] text-white/50">
            <span className="uppercase tracking-wider">{language || 'code'}</span>
            <div className="flex items-center gap-1.5">
                {canPreview && (
                    <button
                        type="button"
                        onClick={() => onPreview?.(code, lowerLang as 'html' | 'svg' | 'mermaid')}
                        className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-aegis-cyan hover:bg-aegis-cyan/15"
                        title="Preview"
                    >
                        <Eye className="h-3 w-3" />
                        <span>Preview</span>
                    </button>
                )}
                <button
                    type="button"
                    onClick={() => {
                        void handleCopy();
                    }}
                    className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 hover:bg-white/10 hover:text-white"
                    title="Copy"
                >
                    {copied ? <Check className="h-3 w-3 text-emerald-400" /> : <Copy className="h-3 w-3" />}
                    <span>{copied ? 'Copied' : 'Copy'}</span>
                </button>
                <button
                    type="button"
                    onClick={handleDownload}
                    className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 hover:bg-white/10 hover:text-white"
                    title="Download"
                >
                    <Download className="h-3 w-3" />
                </button>
            </div>
        </div>
    );
};

function buildMarkdownComponents(
    onPreviewCode: (code: string, lang: 'html' | 'svg' | 'mermaid') => void,
): Components {
    return {
        ...MARKDOWN_COMPONENTS,
        pre: ({ children }) => {
            let lang = '';
            let rawCode = '';
            if (React.isValidElement<{ className?: string; children?: React.ReactNode }>(children)) {
                const match = /language-([A-Za-z0-9_-]+)/.exec(children.props.className ?? '');
                if (match) lang = match[1];
                rawCode = String(children.props.children ?? '').replace(/\n$/, '');
            }
            return (
                <div className="my-2 overflow-hidden rounded-lg border border-white/10 bg-black/50">
                    {rawCode && (
                        <CodeBlockToolbar
                            code={rawCode}
                            language={lang}
                            onPreview={onPreviewCode}
                        />
                    )}
                    <pre className="overflow-x-auto p-3 font-mono text-xs leading-relaxed [&_code]:bg-transparent [&_code]:p-0 [&_code]:text-white/90">
                        {children}
                    </pre>
                </div>
            );
        },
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
    precedingUserPrompt?: string | null;
    isGenerating?: boolean;
    isOwner?: boolean;
    lastRoutingModelId?: string | null;
    onRetryWithAlternateModel?: (prompt: string, failedModelId?: string | null) => void;
    onSaveAsSkill?: (content: string) => void;
    onSelectSuggestion: (suggestion: string) => void;
    onOpenVideoStudio?: (projectId: string) => void;
    markdownComponents: Components;
}> = ({
    message,
    tenantId,
    sessionKey,
    agentName,
    avatarId,
    customAvatarUrl,
    skipInitialAnim,
    precedingUserPrompt,
    isGenerating,
    lastRoutingModelId,
    onRetryWithAlternateModel,
    onSaveAsSkill,
    onSelectSuggestion,
    onOpenVideoStudio,
    markdownComponents,
}) => {
    const { lang } = useTranslation();
    const [copiedReply, setCopiedReply] = useState(false);
    const [feedbackSent, setFeedbackSent] = useState<'up' | 'down' | null>(null);
    const isAssistant = message.role === 'assistant';
    const isUser = message.role === 'user';
    const isSystem = message.role === 'system';
    const rawContent = typeof message.content === 'string' ? message.content : String(message.content ?? '');
    const isThought = message.type === 'thought';
    const modelIdForFeedback = message.routingInfo?.model_id || lastRoutingModelId || null;

    const handleCopyReply = async () => {
        try {
            await navigator.clipboard.writeText(cleanContent);
            setCopiedReply(true);
            setTimeout(() => setCopiedReply(false), 1500);
        } catch {
            // Ignore clipboard failures.
        }
    };

    const submitFeedback = async (helpful: boolean) => {
        if (feedbackSent !== null) return;
        setFeedbackSent(helpful ? 'up' : 'down');
        if (tenantId && sessionKey && modelIdForFeedback) {
            try {
                await fetch('/api/router/v3/feedback', {
                    method: 'POST',
                    headers: {
                        'Content-Type': 'application/json',
                        'x-citadel-tenant': tenantId,
                        'x-citadel-key': sessionKey,
                    },
                    body: JSON.stringify({
                        model_id: modelIdForFeedback,
                        task_type: message.routingInfo?.task_type ?? 'chat',
                        helpful,
                    }),
                });
            } catch {
                // Non-blocking feedback telemetry.
            }
        }
        if (!helpful && !isGenerating && precedingUserPrompt && onRetryWithAlternateModel) {
            onRetryWithAlternateModel(precedingUserPrompt, modelIdForFeedback);
        }
    };
    const videoExtracted = isThought
        ? { cleanContent: rawContent, videoProjectIds: [] as string[] }
        : extractVideoCardsFromMessage(rawContent, isAssistant);
    const optionsExtracted =
        isAssistant && !isThought
            ? extractProjectOptionsFromMessage(videoExtracted.cleanContent)
            : { cleanContent: videoExtracted.cleanContent, optionsData: null };
    const followupsExtracted =
        isAssistant && !isThought
            ? extractFollowupsFromMessage(optionsExtracted.cleanContent)
            : { cleanContent: optionsExtracted.cleanContent, followups: [] };
    const cleanContent = followupsExtracted.cleanContent;
    const videoProjectIds = videoExtracted.videoProjectIds;
    const hasMissionCard = Boolean(message.missionProgress);
    const hasRichCard =
        hasMissionCard ||
        videoProjectIds.length > 0 ||
        Boolean(optionsExtracted.optionsData);
    const isWideMessage = cleanContent.length > 280 || hasRichCard;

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
                hasMissionCard && "w-full",
                isUser ? "items-end" : "items-start"
            )}>
                <div className="flex items-center gap-2 px-1">
                    {isUser && <span className="text-[10px] font-mono text-white/40 uppercase">{tenantId || "Vos"}</span>}
                    {isAssistant && <span className="text-[10px] font-mono text-aegis-cyan/80 font-bold uppercase">{agentName || "Aegis"}</span>}
                    {isSystem && <span className="text-[10px] font-mono text-aegis-purple/60 uppercase">System log</span>}
                </div>
                {message.missionProgress ? (
                    <MissionControlCard progress={message.missionProgress} />
                ) : (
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
                        ) : cleanContent ? (
                            <ReactMarkdown remarkPlugins={[remarkGfm]} components={markdownComponents}>{cleanContent}</ReactMarkdown>
                        ) : null}
                        {optionsExtracted.optionsData && (
                            <ProjectOptionsCard
                                data={optionsExtracted.optionsData}
                                tenantId={tenantId}
                                sessionKey={sessionKey}
                                onSelectSuggestion={onSelectSuggestion}
                            />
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
                )}
                {followupsExtracted.followups.length > 0 && (
                    <FollowupChips
                        chips={followupsExtracted.followups}
                        onSelectSuggestion={onSelectSuggestion}
                    />
                )}
                <div className="flex flex-wrap items-center gap-2 px-1 mt-0.5">
                    <span className="text-[9px] font-mono text-white/15">
                        {new Date(message.timestamp).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' })}
                    </span>
                    {isAssistant && message.type === 'text' && cleanContent.length > 0 && !hasMissionCard && (
                        <>
                            {message.routingInfo?.model_id && (
                                <span
                                    className="text-[9px] font-mono px-1.5 py-0.5 rounded bg-white/[0.04] border border-white/10 text-white/40 max-w-[180px] truncate"
                                    title={message.routingInfo.provider}
                                >
                                    {message.routingInfo.model_id.split('/').slice(-1)[0]}
                                </span>
                            )}
                            <button
                                type="button"
                                onClick={() => {
                                    void handleCopyReply();
                                }}
                                className="p-1 rounded text-white/25 hover:text-white/75 hover:bg-white/5 transition-colors"
                                title={lang === 'en' ? 'Copy reply' : 'Copiar respuesta'}
                                aria-label={lang === 'en' ? 'Copy reply' : 'Copiar respuesta'}
                            >
                                {copiedReply ? <Check className="w-3 h-3 text-emerald-400" /> : <Copy className="w-3 h-3" />}
                            </button>
                            <button
                                type="button"
                                onClick={() => {
                                    void submitFeedback(true);
                                }}
                                disabled={feedbackSent !== null}
                                className={cn(
                                    'p-1 rounded transition-colors disabled:opacity-80',
                                    feedbackSent === 'up'
                                        ? 'text-emerald-400 bg-emerald-500/10'
                                        : 'text-white/25 hover:text-emerald-300 hover:bg-white/5',
                                )}
                                title={lang === 'en' ? 'Good response (favors this model)' : 'Buena respuesta (favorece este modelo)'}
                                aria-label={lang === 'en' ? 'Good response' : 'Buena respuesta'}
                            >
                                <ThumbsUp className="w-3 h-3" />
                            </button>
                            <button
                                type="button"
                                onClick={() => {
                                    void submitFeedback(false);
                                }}
                                disabled={feedbackSent !== null || isGenerating}
                                className={cn(
                                    'inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-[9px] font-mono transition-colors disabled:opacity-60',
                                    feedbackSent === 'down'
                                        ? 'text-amber-300 bg-amber-500/10'
                                        : 'text-white/25 hover:text-amber-300 hover:bg-white/5',
                                )}
                                title={
                                    lang === 'en'
                                        ? 'Bad response — penalize model and retry with another'
                                        : 'Mala respuesta — penalizar modelo y reintentar con otro'
                                }
                                aria-label={lang === 'en' ? 'Retry with another model' : 'Reintentar con otro modelo'}
                            >
                                <ThumbsDown className="w-3 h-3" />
                                {precedingUserPrompt && !isGenerating && (
                                    <span>{lang === 'en' ? 'Retry' : 'Otro modelo'}</span>
                                )}
                            </button>
                            {onSaveAsSkill && (
                                <button
                                    type="button"
                                    onClick={() => onSaveAsSkill(cleanContent)}
                                    className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-[9px] font-mono text-white/25 hover:text-aegis-cyan hover:bg-aegis-cyan/10 transition-colors"
                                    title={lang === 'en' ? 'Save solution as SKILL.md template' : 'Guardar solución como plantilla SKILL.md'}
                                >
                                    <BookmarkPlus className="w-3 h-3" />
                                    <span className="hidden sm:inline">Skill</span>
                                </button>
                            )}
                        </>
                    )}
                </div>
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


interface MessageListProps {
    scrollRef: React.RefObject<HTMLDivElement>;
    messages: Message[];
    hasMoreHistory: boolean;
    isLoadingHistory: boolean;
    nextHistoryBeforeIndex: number | null;
    tenantId?: string | null;
    sessionKey?: string | null;
    agentName?: string | null;
    avatarId?: string;
    customAvatarUrl?: string;
    cleanOnOpen: boolean;
    onScroll: () => void;
    onWheel: (e: React.WheelEvent<HTMLElement>) => void;
    onTouchStart: (e: React.TouchEvent<HTMLElement>) => void;
    onTouchEnd: (e: React.TouchEvent<HTMLElement>) => void;
    onManualHistoryLoad: () => void;
    onToggleCleanOnOpen: () => void;
    onSelectSuggestion: (suggestion: string) => void;
    onOpenVideoStudio: (projectId: string) => void;
    isGenerating?: boolean;
    isOwner?: boolean;
    lastRoutingModelId?: string | null;
    onRetryWithAlternateModel?: (prompt: string, failedModelId?: string | null) => void;
}

export const MessageList: React.FC<MessageListProps> = ({
    scrollRef,
    messages,
    hasMoreHistory,
    isLoadingHistory,
    nextHistoryBeforeIndex,
    tenantId,
    sessionKey,
    agentName,
    avatarId,
    customAvatarUrl,
    cleanOnOpen,
    onScroll,
    onWheel,
    onTouchStart,
    onTouchEnd,
    onManualHistoryLoad,
    onToggleCleanOnOpen,
    onSelectSuggestion,
    onOpenVideoStudio,
    isGenerating,
    isOwner,
    lastRoutingModelId,
    onRetryWithAlternateModel,
}) => {
    const { t, lang } = useTranslation();
    const isEn = lang === 'en';
    const [previewState, setPreviewState] = useState<{ code: string; language: 'html' | 'svg' | 'mermaid' } | null>(null);
    const [skillDraft, setSkillDraft] = useState<{ slug: string; description: string; body: string } | null>(null);
    const [skillStatus, setSkillStatus] = useState<string | null>(null);
    const markdownComponents = React.useMemo(
        () => buildMarkdownComponents((code, language) => setPreviewState({ code, language })),
        [],
    );

    const openSkillDraft = (content: string) => {
        setSkillStatus(null);
        setSkillDraft({
            slug: `workflow-${new Date().toISOString().slice(0, 10)}`,
            description: content.replace(/\s+/g, ' ').trim().slice(0, 90),
            body: content,
        });
    };

    const downloadSkillMd = () => {
        if (!skillDraft) return;
        const safeSlug = skillDraft.slug.trim().toLowerCase().replace(/[^a-z0-9_-]/g, '-') || 'custom-skill';
        const safeDesc = skillDraft.description.replace(/[\r\n"]+/g, ' ').trim();
        const md = `---\nname: ${safeSlug}\ndescription: "${safeDesc}"\n---\n\n${skillDraft.body.trim()}\n`;
        const blob = new Blob([md], { type: 'text/markdown;charset=utf-8' });
        const url = URL.createObjectURL(blob);
        const a = document.createElement('a');
        a.href = url;
        a.download = `${safeSlug}-SKILL.md`;
        a.click();
        URL.revokeObjectURL(url);
        setSkillStatus(isEn ? 'Downloaded SKILL.md draft.' : 'Borrador SKILL.md descargado.');
    };

    const saveSkillToWorkspace = async () => {
        if (!skillDraft || !tenantId || !sessionKey) return;
        setSkillStatus(isEn ? 'Saving...' : 'Guardando...');
        try {
            const res = await fetch('/api/workspace/skills', {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
                body: JSON.stringify(skillDraft),
            });
            if (res.ok) {
                setSkillStatus(isEn ? 'Saved to .aegis/skills/.' : 'Guardado en .aegis/skills/.');
            } else {
                const err = (await res.json().catch(() => ({}))) as { error?: string; detail?: string };
                setSkillStatus(err.detail || err.error || (isEn ? 'Save failed.' : 'No se pudo guardar.'));
            }
        } catch {
            setSkillStatus(isEn ? 'Network error.' : 'Error de red.');
        }
    };

    return (
                <main
                    ref={scrollRef}
                    onScroll={onScroll}
                    onWheel={onWheel}
                    onTouchStart={onTouchStart}
                    onTouchEnd={onTouchEnd}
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
                                onLoad={onManualHistoryLoad}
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
                                    avatarId={avatarId}
                                    customAvatarUrl={customAvatarUrl}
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
                                                onSelectSuggestion(suggestion);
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
                                        onLoad={onManualHistoryLoad}
                                    />
                                )}
                                <button
                                    onClick={() => { void onToggleCleanOnOpen(); }}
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
                                let precedingUserPrompt: string | null = null;
                                if (msg.role === 'assistant') {
                                    for (let j = idx - 1; j >= 0; j -= 1) {
                                        const candidate = messages[j];
                                        if (candidate?.role === 'user' && typeof candidate.content === 'string' && candidate.content.trim().length > 0) {
                                            precedingUserPrompt = candidate.content;
                                            break;
                                        }
                                    }
                                }
                                return (
                                    <MessageItem
                                        key={safeId}
                                        message={msg.id === safeId ? msg : { ...msg, id: safeId }}
                                        tenantId={tenantId}
                                        sessionKey={sessionKey}
                                        agentName={agentName}
                                        avatarId={avatarId}
                                        customAvatarUrl={customAvatarUrl}
                                        skipInitialAnim={safeId.startsWith('hist-')}
                                        precedingUserPrompt={precedingUserPrompt}
                                        isGenerating={isGenerating}
                                        isOwner={isOwner}
                                        lastRoutingModelId={lastRoutingModelId}
                                        onRetryWithAlternateModel={onRetryWithAlternateModel}
                                        onSaveAsSkill={openSkillDraft}
                                        onSelectSuggestion={onSelectSuggestion}
                                        onOpenVideoStudio={(pid) => {
                                            onOpenVideoStudio(pid);
                                        }}
                                        markdownComponents={markdownComponents}
                                    />
                                );
                            })
                        )}
                    </AnimatePresence>
                    <div className="h-12" />
                    {previewState && (
                        <CodePreviewDrawer
                            code={previewState.code}
                            language={previewState.language}
                            onClose={() => setPreviewState(null)}
                        />
                    )}
                    {skillDraft && (
                        <div
                            className="fixed inset-0 z-[130] flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
                            onClick={() => setSkillDraft(null)}
                        >
                            <div
                                className="w-full max-w-lg rounded-2xl border border-white/15 bg-[#0b0f17] p-5 shadow-2xl space-y-3"
                                onClick={(e) => e.stopPropagation()}
                            >
                                <div className="flex items-center justify-between">
                                    <h4 className="text-xs font-mono uppercase tracking-widest text-aegis-cyan flex items-center gap-2">
                                        <BookmarkPlus className="w-4 h-4" />
                                        {isEn ? 'Save as SKILL.md template' : 'Guardar como plantilla SKILL.md'}
                                    </h4>
                                    <button
                                        type="button"
                                        onClick={() => setSkillDraft(null)}
                                        className="p-1 text-white/40 hover:text-white"
                                        aria-label="Close"
                                    >
                                        <X className="w-4 h-4" />
                                    </button>
                                </div>
                                <input
                                    type="text"
                                    value={skillDraft.slug}
                                    onChange={(e) => setSkillDraft({ ...skillDraft, slug: e.target.value })}
                                    placeholder="skill-slug"
                                    className="w-full px-3 py-2 rounded-lg bg-black/40 border border-white/10 text-xs font-mono text-white focus:outline-none focus:border-aegis-cyan"
                                />
                                <input
                                    type="text"
                                    value={skillDraft.description}
                                    onChange={(e) => setSkillDraft({ ...skillDraft, description: e.target.value })}
                                    placeholder={isEn ? 'Short description' : 'Descripción breve'}
                                    className="w-full px-3 py-2 rounded-lg bg-black/40 border border-white/10 text-xs font-mono text-white focus:outline-none focus:border-aegis-cyan"
                                />
                                <textarea
                                    rows={6}
                                    value={skillDraft.body}
                                    onChange={(e) => setSkillDraft({ ...skillDraft, body: e.target.value })}
                                    className="w-full px-3 py-2 rounded-lg bg-black/40 border border-white/10 text-xs font-mono text-white focus:outline-none focus:border-aegis-cyan"
                                />
                                {skillStatus && (
                                    <p className="text-[11px] font-mono text-emerald-300">{skillStatus}</p>
                                )}
                                <div className="flex items-center justify-end gap-2 pt-1">
                                    <button
                                        type="button"
                                        onClick={downloadSkillMd}
                                        className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg border border-white/15 bg-white/5 text-xs font-mono text-white/80 hover:text-white"
                                    >
                                        <Download className="w-3.5 h-3.5" />
                                        {isEn ? 'Download SKILL.md' : 'Descargar SKILL.md'}
                                    </button>
                                    {isOwner && (
                                        <button
                                            type="button"
                                            onClick={() => {
                                                void saveSkillToWorkspace();
                                            }}
                                            className="px-3 py-1.5 rounded-lg bg-aegis-cyan text-black text-xs font-mono font-bold hover:bg-aegis-cyan/90"
                                        >
                                            {isEn ? 'Save to workspace' : 'Guardar en workspace'}
                                        </button>
                                    )}
                                </div>
                            </div>
                        </div>
                    )}
                </main>
    );
};
