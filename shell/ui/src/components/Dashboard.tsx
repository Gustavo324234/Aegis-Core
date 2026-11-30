import React, { useState, useEffect, useCallback, Component, Suspense, lazy, type ReactNode } from 'react';
import { motion } from 'framer-motion';
import {
    LayoutDashboard,
    Trello,
    Zap,
    ArrowLeft,
    Plus,
    MoreVertical,
    CheckCircle2,
    Clock,
    AlertCircle,
    TrendingUp,
    Bot,
    Code2,
    Brain,
    Wallet,
    Puzzle,
    RefreshCw,
    Calendar,
    Check,
    Trash2,
    Pencil,
    ListChecks,
    Tag,
    Cpu,
    Sparkles,
    ChevronDown,
    ChevronUp,
} from 'lucide-react';
import { useShallow } from 'zustand/react/shallow';
import { useAegisStore, AgentNodeSummary, AgentRole, ProjectSummary, AgentNodeState, RoutingInfo } from '../store/useAegisStore';
import { useTranslation } from '../i18n';
import type { ModuleSummary } from './modules/types';
import { clsx, type ClassValue } from 'clsx';
import { twMerge } from 'tailwind-merge';

const ModulesAppHub = lazy(() => import('./ModulesAppHub'));
const AgentTreeWidget = lazy(() => import('./AgentTreeWidget'));
const ProjectList = lazy(() => import('./ProjectList').then((m) => ({ default: m.ProjectList })));
const AgentTreeView = lazy(() => import('./AgentTreeView').then((m) => ({ default: m.AgentTreeView })));
const TerminalPanel = lazy(() => import('./workspace/TerminalPanel'));
const CodeViewer = lazy(() => import('./workspace/CodeViewer'));
const GitTimeline = lazy(() => import('./workspace/GitTimeline'));
const PRManagerPanel = lazy(() => import('./workspace/PRManagerPanel'));
const WorkspaceSettings = lazy(() => import('./workspace/WorkspaceSettings'));
const DynamicModulePanel = lazy(() =>
    import('./DynamicModulePanel').then((m) => ({ default: m.DynamicModulePanel })),
);

function cn(...inputs: ClassValue[]) {
    return twMerge(clsx(inputs));
}

class WidgetErrorBoundary extends Component<
    { name: string; children: ReactNode },
    { hasError: boolean }
> {
    constructor(props: { name: string; children: ReactNode }) {
        super(props);
        this.state = { hasError: false };
    }
    static getDerivedStateFromError() {
        return { hasError: true };
    }
    componentDidCatch(error: Error) {
        console.error(`[Widget: ${this.props.name}]`, error);
    }
    render() {
        if (this.state.hasError) {
            return (
                <div className="glass p-6 rounded-2xl border border-red-500/20 flex flex-col items-center justify-center gap-3 min-h-[120px]">
                    <AlertCircle className="w-5 h-5 text-red-500/50" />
                    <p className="text-[10px] font-mono text-white/30 uppercase tracking-widest">{this.props.name} unavailable</p>
                    <button
                        onClick={() => this.setState({ hasError: false })}
                        className="text-[9px] font-mono text-white/20 hover:text-white/50 uppercase tracking-widest underline"
                    >
                        retry
                    </button>
                </div>
            );
        }
        return this.props.children;
    }
}

interface ExpenseEntry {
    id?: number | string;
    amount: number;
    category: string;
    description: string;
    created_at?: string;
}

interface PersonalFact {
    id: number | string;
    category: string;
    fact: string;
    source: string;
    created_at?: string;
}

interface Reminder {
    id: number | string;
    description: string;
    status: 'pending' | 'completed' | string;
    remind_at?: string;
    due_date?: string;
    recurrence?: string;
    created_at?: string;
}

interface PersonalSummaryData {
    ledger?: {
        total?: number;
        totals_by_category?: Record<string, number>;
        recent_entries?: ExpenseEntry[];
    };
    facts?: PersonalFact[];
    reminders?: Reminder[];
}

interface ProjectCard {
    id: string;
    title: string;
    description: string | null;
    status: 'active' | 'archived';
    agentState: AgentNodeState | null;
    model: string | null;
}

function formatRecurrenceLabel(rec?: string): string | null {
    if (!rec) return null;
    const map: Record<string, string> = {
        daily: 'Todos los días',
        weekdays: 'Lunes a viernes',
        weekly: 'Semanal',
        monthly: 'Mensual',
        'weekly:mon': 'Todos los lunes',
        'weekly:tue': 'Todos los martes',
        'weekly:wed': 'Todos los miércoles',
        'weekly:thu': 'Todos los jueves',
        'weekly:fri': 'Todos los viernes',
        'weekly:sat': 'Todos los sábados',
        'weekly:sun': 'Todos los domingos',
    };
    return map[rec] ?? rec;
}

function roleName(role: AgentRole): string {
    switch (role.type) {
        case 'ChatAgent': return 'Asistente Principal';
        case 'ProjectSupervisor': return `Proyecto ${role.project_id}`;
        case 'Supervisor': return role.name;
        case 'Specialist': return role.scope.length > 30 ? role.scope.slice(0, 30) + '…' : role.scope;
    }
}

function mapProjectsToCards(
    projects: ProjectSummary[],
    agentTree: AgentNodeSummary[],
): { backlog: ProjectCard[]; active: ProjectCard[]; verified: ProjectCard[] } {
    const backlog: ProjectCard[] = [];
    const active: ProjectCard[] = [];
    const verified: ProjectCard[] = [];

    for (const project of projects) {
        const rootAgent = project.root_agent_id
            ? agentTree.find((n) => n.id === project.root_agent_id) ?? null
            : null;

        const card: ProjectCard = {
            id: project.project_id,
            title: project.name,
            description: project.description,
            status: project.status,
            agentState: rootAgent?.state ?? null,
            model: rootAgent?.model ?? null,
        };

        if (project.status === 'archived') {
            verified.push(card);
        } else if (rootAgent?.state === 'Running') {
            active.push(card);
        } else {
            backlog.push(card);
        }
    }

    return { backlog, active, verified };
}

const AgentStateBadge: React.FC<{ state: AgentNodeState | null }> = ({ state }) => {
    if (!state) return null;
    if (state === 'Running') {
        return (
            <span className="flex items-center gap-1.5">
                <span className="w-1.5 h-1.5 rounded-full bg-aegis-cyan animate-pulse" />
                <span className="text-[9px] font-mono text-aegis-cyan uppercase">Running</span>
            </span>
        );
    }
    if (state === 'Complete') {
        return (
            <span className="flex items-center gap-1.5">
                <span className="w-1.5 h-1.5 rounded-full bg-green-500" />
                <span className="text-[9px] font-mono text-green-500 uppercase">Complete</span>
            </span>
        );
    }
    if (state === 'Idle' || state === 'WaitingReport') {
        return (
            <span className="flex items-center gap-1.5">
                <span className="w-1.5 h-1.5 rounded-full bg-white/30" />
                <span className="text-[9px] font-mono text-white/30 uppercase">{state === 'WaitingReport' ? 'Waiting' : 'Idle'}</span>
            </span>
        );
    }
    return (
        <span className="flex items-center gap-1.5">
            <span className="w-1.5 h-1.5 rounded-full bg-red-500" />
            <span className="text-[9px] font-mono text-red-400 uppercase">Failed</span>
        </span>
    );
};

const KanbanColumn: React.FC<{
    title: string;
    projects: ProjectCard[];
    icon: React.ReactNode;
    color: string;
}> = ({ title, projects, icon, color }) => (
    <div className="flex flex-col gap-3 w-full min-w-[260px]">
        <div className="flex items-center justify-between px-2">
            <div className="flex items-center gap-2">
                <div className={cn('p-1.5 rounded-lg bg-opacity-20', color)}>{icon}</div>
                <h3 className="text-xs font-mono font-bold uppercase tracking-widest text-white/70">{title}</h3>
                <span className="text-[10px] font-mono bg-white/5 px-2 py-0.5 rounded-full text-white/40">{projects.length}</span>
            </div>
            <Plus className="w-4 h-4 text-white/20" />
        </div>

        <div className="flex flex-col gap-3 min-h-[260px] rounded-2xl bg-white/[0.02] border border-white/[0.05] p-3">
            {projects.length === 0 ? (
                <div className="flex flex-col items-center justify-center py-10 gap-2 text-center">
                    <p className="text-[10px] font-mono text-white/20 uppercase tracking-widest">Sin proyectos</p>
                </div>
            ) : (
                projects.map((project, idx) => (
                    <motion.div
                        key={project.id}
                        initial={{ opacity: 0, y: 10 }}
                        animate={{ opacity: 1, y: 0 }}
                        transition={{ delay: idx * 0.04 }}
                        className="glass p-4 rounded-xl border border-white/10 hover:border-aegis-cyan/30 transition-all group"
                    >
                        <div className="flex justify-between items-start mb-2">
                            <AgentStateBadge state={project.agentState} />
                            <MoreVertical className="w-3.5 h-3.5 text-white/15" />
                        </div>
                        <h4 className="text-xs font-medium text-white/90 leading-relaxed mb-1">{project.title}</h4>
                        {project.description && (
                            <p className="text-[10px] text-white/40 leading-relaxed line-clamp-2 mb-1.5">{project.description}</p>
                        )}
                        {project.model && <p className="text-[9px] font-mono text-white/25">{project.model}</p>}
                    </motion.div>
                ))
            )}
        </div>
    </div>
);

const ApiCostWidget: React.FC<{ lastRoutingInfo: RoutingInfo | null }> = ({ lastRoutingInfo }) => (
    <div className="glass p-5 rounded-2xl border border-white/10 flex flex-col gap-4">
        <div className="flex items-center gap-3">
            <div className="p-2 rounded-xl bg-aegis-cyan/10 text-aegis-cyan">
                <Zap className="w-4 h-4" />
            </div>
            <div>
                <h3 className="text-sm font-bold text-white">Última Inferencia IA</h3>
                <p className="text-[10px] text-white/40 font-mono uppercase">Enrutamiento inteligente</p>
            </div>
        </div>
        {!lastRoutingInfo ? (
            <p className="text-xs font-mono text-white/35">Todavía no hubo turnos de inferencia en esta sesión.</p>
        ) : (
            <div className="grid grid-cols-2 sm:grid-cols-4 gap-3 text-xs">
                <div className="p-3 rounded-xl bg-white/[0.03] border border-white/5">
                    <span className="text-[9px] font-mono text-white/40 uppercase block">Proveedor</span>
                    <span className="font-bold text-aegis-cyan">{lastRoutingInfo.provider}</span>
                </div>
                <div className="p-3 rounded-xl bg-white/[0.03] border border-white/5">
                    <span className="text-[9px] font-mono text-white/40 uppercase block">Modelo</span>
                    <span className="font-mono text-white truncate block">{lastRoutingInfo.model_id}</span>
                </div>
                <div className="p-3 rounded-xl bg-white/[0.03] border border-white/5">
                    <span className="text-[9px] font-mono text-white/40 uppercase block">Latencia</span>
                    <span className="font-mono text-white">{lastRoutingInfo.latency_ms} ms</span>
                </div>
                <div className="p-3 rounded-xl bg-white/[0.03] border border-white/5">
                    <span className="text-[9px] font-mono text-white/40 uppercase block">Tipo</span>
                    <span className="font-mono text-white/80">{lastRoutingInfo.task_type}</span>
                </div>
            </div>
        )}
    </div>
);

type SpaceSection = 'overview' | 'apps' | 'advanced';
type SummaryFocus = 'smart' | 'reminders' | 'memory' | 'expenses';
type AdvancedSubTab = 'agents' | 'workspace';

const Dashboard: React.FC = () => {
    const { t } = useTranslation();
    const {
        setCurrentView,
        system_metrics,
        tenantId,
        sessionKey,
        isAgentStreamConnected,
        systemState,
        activeProjects,
        agentTree,
        lastRoutingInfo,
    } = useAegisStore(
        useShallow((s) => ({
            setCurrentView: s.setCurrentView,
            system_metrics: s.system_metrics,
            tenantId: s.tenantId,
            sessionKey: s.sessionKey,
            isAgentStreamConnected: s.isAgentStreamConnected,
            systemState: s.systemState,
            activeProjects: s.activeProjects,
            agentTree: s.agentTree,
            lastRoutingInfo: s.lastRoutingInfo,
        })),
    );

    const [activeSection, setActiveSection] = useState<SpaceSection>('overview');
    const [summaryFocus, setSummaryFocus] = useState<SummaryFocus>('smart');
    const [advancedSubTab, setAdvancedSubTab] = useState<AdvancedSubTab>('agents');
    const [selectedModuleView, setSelectedModuleView] = useState<string>('store');
    const [selectedProjectId, setSelectedProjectId] = useState<string | null>(null);
    const [showKanban, setShowKanban] = useState(false);

    // Personal summary data (adaptive, zero empty box clutter)
    const [summary, setSummary] = useState<PersonalSummaryData | null>(null);
    const [modules, setModules] = useState<ModuleSummary[]>([]);
    const [loadingSummary, setLoadingSummary] = useState(false);
    const [isConsolidating, setIsConsolidating] = useState(false);
    const [feedbackMsg, setFeedbackMsg] = useState<string | null>(null);

    // Fact inline edit state
    const [editingFactId, setEditingFactId] = useState<number | string | null>(null);
    const [editingFactText, setEditingFactText] = useState('');
    const [editingFactCategory, setEditingFactCategory] = useState('general');
    const [savingFact, setSavingFact] = useState(false);

    // Antigravity Bridge state (kept inside Advanced tab)
    const [agyInstruction, setAgyInstruction] = useState('');
    const [agySending, setAgySending] = useState(false);
    const [agyFeedback, setAgyFeedback] = useState<string | null>(null);

    const fetchWorkspaceOverview = useCallback(async () => {
        if (!tenantId || !sessionKey) return;
        setLoadingSummary(true);
        try {
            const headers = { 'x-citadel-tenant': tenantId, 'x-citadel-key': sessionKey };
            const [sumRes, modRes] = await Promise.all([
                fetch('/api/personal/summary', { headers }),
                fetch('/api/router/modules', { headers }),
            ]);
            if (sumRes.ok) {
                setSummary((await sumRes.json()) as PersonalSummaryData);
            } else {
                setSummary({ ledger: { total: 0, totals_by_category: {}, recent_entries: [] }, facts: [], reminders: [] });
            }
            if (modRes.ok) {
                const modData = (await modRes.json()) as { modules?: ModuleSummary[] };
                setModules(modData.modules || []);
            }
        } catch {
            setSummary({ ledger: { total: 0, totals_by_category: {}, recent_entries: [] }, facts: [], reminders: [] });
        } finally {
            setLoadingSummary(false);
        }
    }, [tenantId, sessionKey]);

    useEffect(() => {
        void fetchWorkspaceOverview();
    }, [fetchWorkspaceOverview]);

    const handleConsolidateChronos = async () => {
        if (!tenantId || !sessionKey || isConsolidating) return;
        setIsConsolidating(true);
        setFeedbackMsg(null);
        try {
            const res = await fetch('/api/personal/chronos/consolidate', {
                method: 'POST',
                headers: { 'x-citadel-tenant': tenantId, 'x-citadel-key': sessionKey },
            });
            setFeedbackMsg(res.ok ? 'Memoria actualizada desde tus chats recientes.' : 'No se pudo sincronizar la memoria ahora.');
            if (res.ok) await fetchWorkspaceOverview();
        } catch {
            setFeedbackMsg('Error de red al sincronizar la memoria.');
        } finally {
            setIsConsolidating(false);
            setTimeout(() => setFeedbackMsg(null), 4000);
        }
    };

    const handleSaveFactEdit = async (factId: number | string) => {
        if (!tenantId || !sessionKey || !editingFactText.trim() || savingFact) return;
        setSavingFact(true);
        try {
            const res = await fetch(`/api/personal/facts/${factId}`, {
                method: 'PUT',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId,
                    'x-citadel-key': sessionKey,
                },
                body: JSON.stringify({ category: editingFactCategory, fact: editingFactText.trim() }),
            });
            if (res.ok) {
                setEditingFactId(null);
                setFeedbackMsg('Nota actualizada.');
                await fetchWorkspaceOverview();
            }
        } finally {
            setSavingFact(false);
            setTimeout(() => setFeedbackMsg(null), 3000);
        }
    };

    const handleDeleteFact = async (factId: number | string) => {
        if (!tenantId || !sessionKey) return;
        const res = await fetch(`/api/personal/facts/${factId}`, {
            method: 'DELETE',
            headers: { 'x-citadel-tenant': tenantId, 'x-citadel-key': sessionKey },
        });
        if (res.ok) await fetchWorkspaceOverview();
    };

    const handleCompleteReminder = async (id: number | string) => {
        if (!tenantId || !sessionKey) return;
        await fetch(`/api/personal/reminders/${id}/complete`, {
            method: 'POST',
            headers: { 'x-citadel-tenant': tenantId, 'x-citadel-key': sessionKey },
        });
        await fetchWorkspaceOverview();
    };

    const handleDeleteReminder = async (id: number | string) => {
        if (!tenantId || !sessionKey) return;
        await fetch(`/api/personal/reminders/${id}`, {
            method: 'DELETE',
            headers: { 'x-citadel-tenant': tenantId, 'x-citadel-key': sessionKey },
        });
        await fetchWorkspaceOverview();
    };

    const handleDeleteExpense = async (id: number | string | undefined) => {
        if (!tenantId || !sessionKey || id === undefined || id === null) return;
        const res = await fetch(`/api/personal/expenses/${id}`, {
            method: 'DELETE',
            headers: { 'x-citadel-tenant': tenantId, 'x-citadel-key': sessionKey },
        });
        if (res.ok) await fetchWorkspaceOverview();
    };

    const handleSendToAntigravity = async (e: React.FormEvent) => {
        e.preventDefault();
        if (!agyInstruction.trim() || agySending) return;
        setAgySending(true);
        setAgyFeedback(null);
        try {
            const res = await fetch('/api/antigravity/ide/outbox', {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    'x-citadel-tenant': tenantId || 'default',
                    'x-citadel-key': sessionKey || '',
                },
                body: JSON.stringify({ instruction: agyInstruction.trim(), dispatch_sdk: true }),
            });
            if (res.ok) {
                setAgyInstruction('');
                setAgyFeedback('Enviado a Google Antigravity (SDK + IDE).');
            } else {
                setAgyFeedback('No se pudo enviar la instrucción a Antigravity.');
            }
        } catch {
            setAgyFeedback('Error de red al contactar Antigravity Bridge.');
        } finally {
            setAgySending(false);
        }
    };

    const totalAmount = summary?.ledger?.total ?? 0;
    const categoryTotals = summary?.ledger?.totals_by_category ?? {};
    const recentExpenses = summary?.ledger?.recent_entries ?? [];
    const facts = summary?.facts ?? [];
    const reminders = summary?.reminders ?? [];
    const pendingReminders = reminders.filter((r) => r.status !== 'completed');
    const activeModules = modules.filter((m) => m.active);
    const { backlog, active, verified } = mapProjectsToCards(activeProjects, agentTree);

    const hasReminders = reminders.length > 0;
    const hasFacts = facts.length > 0;
    const hasExpenses = totalAmount > 0 || recentExpenses.length > 0;
    const hasAgents = agentTree.length > 0;
    const hasActiveModules = activeModules.length > 0;
    const isEverythingEmpty = !hasReminders && !hasFacts && !hasExpenses && !hasAgents && !hasActiveModules;

    const showRemindersCard = summaryFocus === 'reminders' || (summaryFocus === 'smart' && hasReminders);
    const showFactsCard = summaryFocus === 'memory' || (summaryFocus === 'smart' && hasFacts);
    const showExpensesCard = summaryFocus === 'expenses' || (summaryFocus === 'smart' && hasExpenses);
    const showAgentsCard = summaryFocus === 'smart' && hasAgents;
    const showActiveModulesCard = summaryFocus === 'smart' && hasActiveModules;

    return (
        <div className="h-full w-full flex flex-col bg-black text-white overflow-hidden">
            {/* Minimalist Unified Top Header */}
            <header
                className="shrink-0 border-b border-white/5 flex items-center justify-between px-4 sm:px-6 bg-black/50 backdrop-blur-2xl z-50 gap-3"
                style={{ height: '52px' }}
            >
                <div className="flex items-center gap-3">
                    <button
                        onClick={() => setCurrentView('chat')}
                        className="group flex items-center gap-2 px-2.5 py-1.5 rounded-lg bg-white/[0.04] hover:bg-white/[0.08] border border-white/10 text-xs text-white/75 hover:text-aegis-cyan transition-all"
                    >
                        <ArrowLeft className="w-3.5 h-3.5 group-hover:-translate-x-0.5 transition-transform" />
                        <span className="hidden sm:inline">{t('back_to_chat')}</span>
                    </button>
                    <div className="flex items-center gap-2">
                        <LayoutDashboard className="w-4 h-4 text-aegis-cyan" />
                        <h1 className="text-xs font-semibold tracking-wide text-white hidden md:block">
                            {t('my_space')}
                        </h1>
                    </div>
                </div>

                {/* Clean 3-tab segmented switcher */}
                <div className="flex items-center gap-1 p-1 rounded-xl bg-white/[0.04] border border-white/10">
                    {(
                        [
                            { id: 'overview', label: t('space_tab_overview'), icon: Sparkles },
                            { id: 'apps', label: t('space_tab_apps'), icon: Puzzle },
                            { id: 'advanced', label: t('space_tab_advanced'), icon: Code2 },
                        ] as const
                    ).map((tab) => {
                        const Icon = tab.icon;
                        const isActive = activeSection === tab.id;
                        return (
                            <button
                                key={tab.id}
                                onClick={() => setActiveSection(tab.id)}
                                className={cn(
                                    'flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium transition-all',
                                    isActive
                                        ? 'bg-aegis-cyan text-black font-semibold shadow-sm'
                                        : 'text-white/60 hover:text-white',
                                )}
                            >
                                <Icon className="w-3.5 h-3.5" />
                                <span>{tab.label}</span>
                            </button>
                        );
                    })}
                </div>

                <div className="flex items-center gap-2">
                    <button
                        onClick={() => { void fetchWorkspaceOverview(); }}
                        disabled={loadingSummary}
                        className="p-2 rounded-lg hover:bg-white/5 text-white/45 hover:text-aegis-cyan transition-colors disabled:opacity-40"
                        title={t('sync_now')}
                    >
                        <RefreshCw className={cn('w-3.5 h-3.5', loadingSummary && 'animate-spin text-aegis-cyan')} />
                    </button>
                    <div
                        className={cn(
                            'w-2 h-2 rounded-full',
                            systemState === 'STATE_OPERATIONAL' ? 'bg-green-500' : 'bg-yellow-500',
                        )}
                        title={systemState}
                    />
                </div>
            </header>

            {/* Main Content */}
            <main className="flex-1 overflow-y-auto p-4 sm:p-8 scrollbar-hide">
                <div className="max-w-6xl mx-auto space-y-6">
                    {/* SECTION 1: ADAPTIVE OVERVIEW */}
                    {activeSection === 'overview' && (
                        <div className="space-y-6">
                            {/* Pill Bar — Focus on Demand */}
                            <div className="flex flex-wrap items-center justify-between gap-3">
                                <div className="flex flex-wrap items-center gap-2">
                                    {(
                                        [
                                            { id: 'smart', label: t('smart_view') },
                                            { id: 'reminders', label: t('reminders_pill', { count: String(pendingReminders.length) }) },
                                            { id: 'memory', label: t('memory_pill', { count: String(facts.length) }) },
                                            {
                                                id: 'expenses',
                                                label: hasExpenses
                                                    ? t('expenses_pill_amount', { amount: totalAmount.toLocaleString('es-AR', { maximumFractionDigits: 0 }) })
                                                    : t('expenses_pill'),
                                            },
                                        ] as const
                                    ).map((pill) => (
                                        <button
                                            key={pill.id}
                                            onClick={() => setSummaryFocus(pill.id)}
                                            className={cn(
                                                'px-3 py-1.5 rounded-full text-xs font-mono border transition-all',
                                                summaryFocus === pill.id
                                                    ? 'bg-aegis-cyan/15 border-aegis-cyan/40 text-aegis-cyan font-semibold'
                                                    : 'bg-white/[0.03] border-white/10 text-white/55 hover:text-white',
                                            )}
                                        >
                                            {pill.label}
                                        </button>
                                    ))}
                                </div>

                                {(summaryFocus === 'memory' || hasFacts) && (
                                    <button
                                        onClick={() => { void handleConsolidateChronos(); }}
                                        disabled={isConsolidating}
                                        className="px-3 py-1.5 rounded-xl bg-white/[0.04] hover:bg-aegis-cyan/15 border border-white/10 hover:border-aegis-cyan/35 text-xs font-mono text-white/70 hover:text-aegis-cyan flex items-center gap-1.5 transition-all disabled:opacity-50"
                                    >
                                        {isConsolidating ? <Loader2Icon /> : <RefreshCw className="w-3.5 h-3.5" />}
                                        <span>Sincronizar memoria</span>
                                    </button>
                                )}
                            </div>

                            {feedbackMsg && (
                                <div className="px-4 py-2.5 rounded-xl bg-aegis-cyan/10 border border-aegis-cyan/25 text-xs font-mono text-aegis-cyan">
                                    {feedbackMsg}
                                </div>
                            )}

                            {/* Calm Minimalist Empty State when user hasn't used widgets yet */}
                            {summaryFocus === 'smart' && isEverythingEmpty ? (
                                <div className="glass p-8 sm:p-10 rounded-2xl border border-white/10 text-center max-w-2xl mx-auto space-y-5">
                                    <div className="w-12 h-12 rounded-2xl bg-aegis-cyan/10 border border-aegis-cyan/25 flex items-center justify-center mx-auto">
                                        <Sparkles className="w-6 h-6 text-aegis-cyan" />
                                    </div>
                                    <div className="space-y-2">
                                        <h2 className="text-xl font-semibold text-white">
                                            {t('space_empty_title')}
                                        </h2>
                                        <p className="text-sm text-white/55 leading-relaxed">
                                            {t('space_empty_desc')}
                                        </p>
                                    </div>
                                    <div className="flex flex-wrap items-center justify-center gap-2.5 pt-2">
                                        <button
                                            onClick={() => setCurrentView('chat')}
                                            className="px-4 py-2 rounded-xl bg-aegis-cyan text-black font-medium text-xs hover:opacity-90 transition-opacity"
                                        >
                                            {t('go_to_chat')}
                                        </button>
                                        <button
                                            onClick={() => {
                                                setSelectedModuleView('store');
                                                setActiveSection('apps');
                                            }}
                                            className="px-4 py-2 rounded-xl bg-white/[0.06] hover:bg-white/[0.1] border border-white/10 text-xs text-white/85 transition-colors"
                                        >
                                            {t('explore_mini_apps')}
                                        </button>
                                        <button
                                            onClick={() => { void handleConsolidateChronos(); }}
                                            disabled={isConsolidating}
                                            className="px-4 py-2 rounded-xl bg-white/[0.04] hover:bg-white/[0.08] border border-white/10 text-xs text-white/60 transition-colors"
                                        >
                                            {isConsolidating ? t('syncing') : t('review_past_chats')}
                                        </button>
                                    </div>
                                </div>
                            ) : (
                                <div className="grid grid-cols-1 lg:grid-cols-12 gap-6">
                                    {/* Active Mini-Apps Quick Strip */}
                                    {showActiveModulesCard && (
                                        <div className="lg:col-span-12 glass p-4 rounded-2xl border border-white/10 flex flex-wrap items-center justify-between gap-3">
                                            <div className="flex items-center gap-2 text-xs font-mono text-white/60">
                                                <Puzzle className="w-4 h-4 text-aegis-cyan" />
                                                <span>{t('active_mini_apps')}</span>
                                            </div>
                                            <div className="flex flex-wrap gap-2">
                                                {activeModules.map((mod) => (
                                                    <button
                                                        key={mod.module_id}
                                                        onClick={() => {
                                                            setSelectedModuleView(mod.module_id);
                                                            setActiveSection('apps');
                                                        }}
                                                        className="px-3 py-1.5 rounded-lg bg-aegis-cyan/10 hover:bg-aegis-cyan/20 border border-aegis-cyan/30 text-xs font-mono text-aegis-cyan transition-colors"
                                                    >
                                                        {mod.display_name.replace('Aegis ', '')}
                                                    </button>
                                                ))}
                                            </div>
                                        </div>
                                    )}

                                    {/* Reminders Card */}
                                    {showRemindersCard && (
                                        <div className={cn('glass p-5 rounded-2xl border border-white/10 space-y-4', summaryFocus === 'reminders' ? 'lg:col-span-12' : 'lg:col-span-6')}>
                                            <div className="flex items-center justify-between">
                                                <div className="flex items-center gap-2.5">
                                                    <Calendar className="w-4 h-4 text-aegis-cyan" />
                                                    <h3 className="text-sm font-semibold text-white">
                                                        {t('reminders_title', { count: String(pendingReminders.length) })}
                                                    </h3>
                                                </div>
                                            </div>
                                            {reminders.length === 0 ? (
                                                <p className="text-xs text-white/45 font-mono py-4">
                                                    {t('reminders_empty')}
                                                </p>
                                            ) : (
                                                <div className="space-y-2">
                                                    {reminders.map((rem, idx) => {
                                                        const when = rem.remind_at || rem.due_date;
                                                        const recLabel = formatRecurrenceLabel(rem.recurrence);
                                                        const isDone = rem.status === 'completed';
                                                        return (
                                                            <div
                                                                key={rem.id ?? idx}
                                                                className={cn(
                                                                    'p-3 rounded-xl bg-white/[0.04] border border-white/5 flex items-start gap-3 text-xs',
                                                                    isDone && 'opacity-50',
                                                                )}
                                                            >
                                                                <ListChecks className={cn('w-4 h-4 mt-0.5 shrink-0', isDone ? 'text-emerald-400' : 'text-aegis-cyan')} />
                                                                <div className="min-w-0 flex-1">
                                                                    <div className={cn('text-white/90', isDone && 'line-through')}>
                                                                        {rem.description}
                                                                    </div>
                                                                    <div className="flex flex-wrap items-center gap-2 mt-1 text-[10px] font-mono text-white/45">
                                                                        {when && <span>{when}</span>}
                                                                        {recLabel && (
                                                                            <span className="px-1.5 py-0.5 rounded bg-aegis-cyan/10 border border-aegis-cyan/25 text-aegis-cyan">
                                                                                {recLabel}
                                                                            </span>
                                                                        )}
                                                                    </div>
                                                                </div>
                                                                <div className="flex items-center gap-1 shrink-0">
                                                                    {!isDone && (
                                                                        <button
                                                                            onClick={() => { void handleCompleteReminder(rem.id); }}
                                                                            className="p-1.5 rounded-lg text-white/45 hover:text-emerald-400 hover:bg-emerald-500/10 transition-colors"
                                                                            title="Completar"
                                                                        >
                                                                            <Check className="w-3.5 h-3.5" />
                                                                        </button>
                                                                    )}
                                                                    <button
                                                                        onClick={() => { void handleDeleteReminder(rem.id); }}
                                                                        className="p-1.5 rounded-lg text-white/45 hover:text-red-400 hover:bg-red-500/10 transition-colors"
                                                                        title="Eliminar"
                                                                    >
                                                                        <Trash2 className="w-3.5 h-3.5" />
                                                                    </button>
                                                                </div>
                                                            </div>
                                                        );
                                                    })}
                                                </div>
                                            )}
                                        </div>
                                    )}

                                    {/* Personal Memory Card */}
                                    {showFactsCard && (
                                        <div className={cn('glass p-5 rounded-2xl border border-white/10 space-y-4', summaryFocus === 'memory' ? 'lg:col-span-12' : 'lg:col-span-6')}>
                                            <div className="flex items-center justify-between">
                                                <div className="flex items-center gap-2.5">
                                                    <Brain className="w-4 h-4 text-aegis-cyan" />
                                                    <h3 className="text-sm font-semibold text-white">
                                                        {t('memory_title', { count: String(facts.length) })}
                                                    </h3>
                                                </div>
                                            </div>
                                            {facts.length === 0 ? (
                                                <p className="text-xs text-white/45 font-mono py-4">
                                                    {t('memory_empty')}
                                                </p>
                                            ) : (
                                                <div className="space-y-2 max-h-[380px] overflow-y-auto pr-1">
                                                    {facts.map((item, idx) => {
                                                        const isEditing = editingFactId === item.id;
                                                        return (
                                                            <div key={item.id ?? idx} className="p-3 rounded-xl bg-white/[0.04] border border-white/5 space-y-2">
                                                                {isEditing ? (
                                                                    <div className="space-y-2">
                                                                        <textarea
                                                                            value={editingFactText}
                                                                            onChange={(e) => setEditingFactText(e.target.value)}
                                                                            rows={2}
                                                                            className="w-full bg-black/50 border border-aegis-cyan/40 rounded-lg px-2.5 py-1.5 text-xs text-white focus:outline-none"
                                                                        />
                                                                        <div className="flex items-center justify-between gap-2">
                                                                            <select
                                                                                value={editingFactCategory}
                                                                                onChange={(e) => setEditingFactCategory(e.target.value)}
                                                                                className="bg-black/50 border border-white/15 rounded-lg px-2 py-1 text-[10px] font-mono text-white/80"
                                                                            >
                                                                                <option value="preferencias">preferencias</option>
                                                                                <option value="rutina">rutina</option>
                                                                                <option value="salud">salud</option>
                                                                                <option value="trabajo">trabajo</option>
                                                                                <option value="familia">familia</option>
                                                                                <option value="general">general</option>
                                                                            </select>
                                                                            <div className="flex gap-1.5">
                                                                                <button
                                                                                    type="button"
                                                                                    onClick={() => setEditingFactId(null)}
                                                                                    className="px-2 py-1 rounded-lg bg-white/5 text-[10px] font-mono text-white/60"
                                                                                >
                                                                                    Cancelar
                                                                                </button>
                                                                                <button
                                                                                    type="button"
                                                                                    disabled={savingFact || !editingFactText.trim()}
                                                                                    onClick={() => { void handleSaveFactEdit(item.id); }}
                                                                                    className="px-2.5 py-1 rounded-lg bg-aegis-cyan/20 border border-aegis-cyan/40 text-[10px] font-mono text-aegis-cyan"
                                                                                >
                                                                                    Guardar
                                                                                </button>
                                                                            </div>
                                                                        </div>
                                                                    </div>
                                                                ) : (
                                                                    <>
                                                                        <div className="flex items-start justify-between gap-2">
                                                                            <p className="text-xs text-white/90 leading-relaxed flex-1">{item.fact}</p>
                                                                            <div className="flex items-center gap-1 shrink-0">
                                                                                <button
                                                                                    type="button"
                                                                                    onClick={() => {
                                                                                        setEditingFactId(item.id);
                                                                                        setEditingFactText(item.fact);
                                                                                        setEditingFactCategory(item.category || 'general');
                                                                                    }}
                                                                                    className="p-1 rounded-lg text-white/40 hover:text-aegis-cyan"
                                                                                    title="Editar"
                                                                                >
                                                                                    <Pencil className="w-3.5 h-3.5" />
                                                                                </button>
                                                                                <button
                                                                                    type="button"
                                                                                    onClick={() => { void handleDeleteFact(item.id); }}
                                                                                    className="p-1 rounded-lg text-white/40 hover:text-red-400"
                                                                                    title="Eliminar"
                                                                                >
                                                                                    <Trash2 className="w-3.5 h-3.5" />
                                                                                </button>
                                                                            </div>
                                                                        </div>
                                                                        <span className="inline-block px-1.5 py-0.5 rounded bg-white/5 border border-white/10 text-[9px] font-mono text-white/45 uppercase">
                                                                            {item.category}
                                                                        </span>
                                                                    </>
                                                                )}
                                                            </div>
                                                        );
                                                    })}
                                                </div>
                                            )}
                                        </div>
                                    )}

                                    {/* Expenses Card (only when data exists or user selected Gastos pill) */}
                                    {showExpensesCard && (
                                        <div className={cn('glass p-5 rounded-2xl border border-white/10 space-y-4', summaryFocus === 'expenses' ? 'lg:col-span-12' : 'lg:col-span-6')}>
                                            <div className="flex items-center justify-between">
                                                <div className="flex items-center gap-2.5">
                                                    <Wallet className="w-4 h-4 text-emerald-400" />
                                                    <h3 className="text-sm font-semibold text-white">{t('expenses_title')}</h3>
                                                </div>
                                                <span className="text-lg font-mono font-bold text-emerald-400">
                                                    ${totalAmount.toLocaleString('es-AR', { minimumFractionDigits: 2, maximumFractionDigits: 2 })}
                                                </span>
                                            </div>

                                            {recentExpenses.length === 0 ? (
                                                <p className="text-xs text-white/45 font-mono py-4">
                                                    {t('expenses_empty')}
                                                </p>
                                            ) : (
                                                <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
                                                    <div className="space-y-2">
                                                        <p className="text-[10px] font-mono uppercase text-white/45 flex items-center gap-1.5">
                                                            <Tag className="w-3 h-3 text-emerald-400" /> {t('by_category')}
                                                        </p>
                                                        {Object.entries(categoryTotals).map(([cat, amount]) => {
                                                            const pct = totalAmount > 0 ? Math.round((amount / totalAmount) * 100) : 0;
                                                            return (
                                                                <div key={cat} className="space-y-1 text-xs font-mono">
                                                                    <div className="flex justify-between">
                                                                        <span className="capitalize text-white/80">{cat}</span>
                                                                        <span className="text-white/60">${amount.toLocaleString()} ({pct}%)</span>
                                                                    </div>
                                                                    <div className="h-1.5 bg-white/5 rounded-full overflow-hidden">
                                                                        <div className="h-full bg-emerald-400 rounded-full" style={{ width: `${pct}%` }} />
                                                                    </div>
                                                                </div>
                                                            );
                                                        })}
                                                    </div>
                                                    <div className="space-y-2">
                                                        <p className="text-[10px] font-mono uppercase text-white/45">{t('recent_movements')}</p>
                                                        {recentExpenses.slice(0, 6).map((exp, idx) => (
                                                            <div key={exp.id || idx} className="p-2.5 rounded-xl bg-white/[0.03] border border-white/5 flex items-center justify-between gap-2 text-xs">
                                                                <div className="min-w-0 flex-1">
                                                                    <div className="text-white/90 truncate">{exp.description}</div>
                                                                    <div className="text-[10px] font-mono text-white/40 uppercase">{exp.category}</div>
                                                                </div>
                                                                <span className="font-mono font-bold text-emerald-400 shrink-0">-${exp.amount.toLocaleString()}</span>
                                                                {exp.id !== undefined && exp.id !== null && (
                                                                    <button
                                                                        type="button"
                                                                        onClick={() => { void handleDeleteExpense(exp.id); }}
                                                                        className="p-1 rounded-lg text-white/40 hover:text-red-400 hover:bg-red-500/10 transition-colors shrink-0"
                                                                        title={t('delete_expense')}
                                                                    >
                                                                        <Trash2 className="w-3.5 h-3.5" />
                                                                    </button>
                                                                )}
                                                            </div>
                                                        ))}
                                                    </div>
                                                </div>
                                            )}
                                        </div>
                                    )}

                                    {/* Background Agents Summary when active */}
                                    {showAgentsCard && (
                                        <div className="lg:col-span-6 glass p-5 rounded-2xl border border-white/10 space-y-3">
                                            <div className="flex items-center justify-between">
                                                <div className="flex items-center gap-2.5">
                                                    <Bot className="w-4 h-4 text-aegis-purple" />
                                                    <h3 className="text-sm font-semibold text-white">{t('background_tasks')}</h3>
                                                </div>
                                                <button
                                                    onClick={() => setActiveSection('advanced')}
                                                    className="text-[11px] font-mono text-aegis-cyan hover:underline"
                                                >
                                                    {t('see_details')}
                                                </button>
                                            </div>
                                            <div className="space-y-2">
                                                {agentTree.map((node) => (
                                                    <div key={node.id} className="p-3 rounded-xl bg-white/[0.04] border border-white/5 flex items-center justify-between text-xs">
                                                        <span className="font-medium text-white/85 truncate">{roleName(node.role)}</span>
                                                        <span className="text-[10px] font-mono uppercase px-2 py-0.5 rounded bg-aegis-purple/15 text-aegis-purple">
                                                            {typeof node.state === 'string' ? node.state : 'Failed'}
                                                        </span>
                                                    </div>
                                                ))}
                                            </div>
                                        </div>
                                    )}
                                </div>
                            )}
                        </div>
                    )}

                    {/* SECTION 2: MINI-APPS & MODULES EMBEDDED */}
                    {activeSection === 'apps' && (
                        <Suspense
                            fallback={
                                <div className="py-20 text-center text-xs font-mono text-white/40">
                                    Cargando Mini-Apps...
                                </div>
                            }
                        >
                            <ModulesAppHub
                                isOpen={true}
                                embedded={true}
                                initialView={selectedModuleView}
                                onClose={() => setActiveSection('overview')}
                                onOpenDevWorkspace={() => {
                                    setActiveSection('advanced');
                                    setAdvancedSubTab('workspace');
                                }}
                            />
                        </Suspense>
                    )}

                    {/* SECTION 3: ADVANCED / DEVELOPER HUB */}
                    {activeSection === 'advanced' && (
                        <div className="space-y-6">
                            <div className="flex flex-wrap items-center justify-between gap-3">
                                <div className="flex items-center gap-2 p-1 rounded-xl bg-white/[0.04] border border-white/10">
                                    <button
                                        onClick={() => setAdvancedSubTab('agents')}
                                        className={cn(
                                            'px-3 py-1.5 rounded-lg text-xs font-mono transition-colors',
                                            advancedSubTab === 'agents'
                                                ? 'bg-aegis-cyan/20 text-aegis-cyan border border-aegis-cyan/30'
                                                : 'text-white/55 hover:text-white',
                                        )}
                                    >
                                        Agentes, Puente &amp; Sistema
                                    </button>
                                    <button
                                        onClick={() => setAdvancedSubTab('workspace')}
                                        className={cn(
                                            'px-3 py-1.5 rounded-lg text-xs font-mono transition-colors',
                                            advancedSubTab === 'workspace'
                                                ? 'bg-aegis-cyan/20 text-aegis-cyan border border-aegis-cyan/30'
                                                : 'text-white/55 hover:text-white',
                                        )}
                                    >
                                        Terminal, Git &amp; Código
                                    </button>
                                </div>

                                <div className="flex items-center gap-4 text-[11px] font-mono text-white/50">
                                    <span className="flex items-center gap-1.5">
                                        <Cpu className="w-3.5 h-3.5 text-aegis-cyan" /> CPU {system_metrics.cpu_load.toFixed(0)}%
                                    </span>
                                    <span>
                                        VRAM {(system_metrics.vram_allocated_mb / 1024).toFixed(1)} GB
                                    </span>
                                    <span>
                                        {isAgentStreamConnected ? '● Stream activo' : '○ Reconectando'}
                                    </span>
                                </div>
                            </div>

                            {advancedSubTab === 'agents' ? (
                                <div className="space-y-6">
                                    <ApiCostWidget lastRoutingInfo={lastRoutingInfo} />

                                    {/* Antigravity Bridge moved here out of main assistant drawer */}
                                    <div className="glass p-5 rounded-2xl border border-aegis-cyan/20 space-y-3">
                                        <div className="flex items-center justify-between">
                                            <span className="text-xs font-mono font-bold uppercase tracking-wider text-aegis-cyan">
                                                ⚡ Puente Google Antigravity (SDK + IDE Hook)
                                            </span>
                                        </div>
                                        <form onSubmit={handleSendToAntigravity} className="flex flex-col sm:flex-row gap-2">
                                            <input
                                                type="text"
                                                value={agyInstruction}
                                                onChange={(e) => setAgyInstruction(e.target.value)}
                                                placeholder="Enviar instrucción directa al agente del IDE..."
                                                className="flex-1 bg-black/50 border border-white/15 rounded-xl px-3 py-2 text-xs text-white placeholder:text-white/30 focus:outline-none focus:border-aegis-cyan/60"
                                            />
                                            <button
                                                type="submit"
                                                disabled={agySending || !agyInstruction.trim()}
                                                className="px-4 py-2 rounded-xl bg-aegis-cyan/20 border border-aegis-cyan/40 text-xs font-mono font-bold text-aegis-cyan hover:bg-aegis-cyan/30 disabled:opacity-40"
                                            >
                                                {agySending ? 'Enviando...' : 'Enviar'}
                                            </button>
                                        </form>
                                        {agyFeedback && <p className="text-xs font-mono text-emerald-300">{agyFeedback}</p>}
                                    </div>

                                    <Suspense fallback={null}>
                                        <WidgetErrorBoundary name="DynamicModulePanel">
                                            <DynamicModulePanel />
                                        </WidgetErrorBoundary>

                                        <WidgetErrorBoundary name="AgentTreeWidget">
                                            <AgentTreeWidget tenantId={tenantId} sessionKey={sessionKey} />
                                        </WidgetErrorBoundary>

                                        <div className="glass rounded-2xl border border-white/10 p-5">
                                            <div className="grid grid-cols-1 md:grid-cols-2 gap-6">
                                                <div>
                                                    <p className="text-[10px] font-mono text-white/40 uppercase tracking-widest mb-2">Proyectos</p>
                                                    <ProjectList
                                                        onSelectProject={setSelectedProjectId}
                                                        selectedProjectId={selectedProjectId}
                                                    />
                                                </div>
                                                <div>
                                                    {selectedProjectId ? (
                                                        <AgentTreeView projectId={selectedProjectId} />
                                                    ) : (
                                                        <p className="text-[11px] font-mono text-white/30 pt-8 text-center">Seleccioná un proyecto</p>
                                                    )}
                                                </div>
                                            </div>
                                        </div>
                                    </Suspense>

                                    <div className="glass rounded-2xl border border-white/10 overflow-hidden">
                                        <button
                                            type="button"
                                            onClick={() => setShowKanban((v) => !v)}
                                            className="w-full px-5 py-3.5 flex items-center justify-between text-xs font-mono uppercase tracking-wider text-white/70 hover:text-white"
                                        >
                                            <span className="flex items-center gap-2">
                                                <Trello className="w-4 h-4 text-aegis-cyan" /> Tablero de Proyectos ({activeProjects.length})
                                            </span>
                                            {showKanban ? <ChevronUp className="w-4 h-4" /> : <ChevronDown className="w-4 h-4" />}
                                        </button>
                                        {showKanban && (
                                            <div className="p-5 pt-1 flex gap-6 overflow-x-auto">
                                                <KanbanColumn title="Backlog" projects={backlog} icon={<Clock className="w-4 h-4" />} color="bg-white/20 text-white" />
                                                <KanbanColumn title="Active" projects={active} icon={<TrendingUp className="w-4 h-4" />} color="bg-aegis-cyan/20 text-aegis-cyan" />
                                                <KanbanColumn title="Verified" projects={verified} icon={<CheckCircle2 className="w-4 h-4" />} color="bg-green-500/20 text-green-500" />
                                            </div>
                                        )}
                                    </div>
                                </div>
                            ) : (
                                <Suspense fallback={null}>
                                    <div className="space-y-6">
                                        <div className="grid grid-cols-1 lg:grid-cols-2 gap-6">
                                            <WidgetErrorBoundary name="TerminalPanel">
                                                <TerminalPanel />
                                            </WidgetErrorBoundary>
                                            <WidgetErrorBoundary name="GitTimeline">
                                                <GitTimeline />
                                            </WidgetErrorBoundary>
                                        </div>
                                        <WidgetErrorBoundary name="CodeViewer">
                                            <CodeViewer />
                                        </WidgetErrorBoundary>
                                        <div className="grid grid-cols-1 lg:grid-cols-12 gap-6">
                                            <div className="lg:col-span-7">
                                                <WidgetErrorBoundary name="PRManagerPanel">
                                                    <PRManagerPanel />
                                                </WidgetErrorBoundary>
                                            </div>
                                            <div className="lg:col-span-5">
                                                <WidgetErrorBoundary name="WorkspaceSettings">
                                                    <WorkspaceSettings />
                                                </WidgetErrorBoundary>
                                            </div>
                                        </div>
                                    </div>
                                </Suspense>
                            )}
                        </div>
                    )}
                </div>
            </main>
        </div>
    );
};

const Loader2Icon = () => (
    <span className="inline-block w-3.5 h-3.5 border-2 border-aegis-cyan/40 border-t-aegis-cyan rounded-full animate-spin" />
);

export default Dashboard;
