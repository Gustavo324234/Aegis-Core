export interface CompositeStep {
    kind: string;
    label?: string;
    payload?: Record<string, unknown>;
    [key: string]: unknown;
}

export interface CompositePlan {
    steps: CompositeStep[];
    summary?: string;
}

export interface RadarActionItem {
    id: number;
    kind: string;
    title: string;
    rationale: string;
    status: string;
    score?: number;
    delivery_tier?: string;
    expires_at?: string | null;
    expired?: boolean;
    proposal_id?: number | null;
    composite_plan?: CompositePlan | null;
    payload?: Record<string, unknown>;
    sources?: (string | Record<string, unknown>)[];
}

export interface RadarResolvedItem {
    id: number;
    kind: string;
    title: string;
    rationale?: string;
    status: string;
    updated_at?: string;
    undo_id?: number | null;
    undo_status?: string;
    undo_expires_at?: string | null;
    reversible?: boolean;
}

export interface RadarOpenLoop {
    id: number;
    kind: string;
    person_hint?: string;
    topic: string;
    due_at?: string | null;
    status?: string;
    created_at?: string;
}

export interface RadarAmbientBriefings {
    briefings: RadarActionItem[];
    open_loops: RadarOpenLoop[];
    watching: RadarActionItem[];
}

export interface RadarStandingOrder {
    id: number;
    name: string;
    trigger_kind: string;
    mode: string;
    enabled: boolean;
    conditions?: Record<string, unknown>;
    consecutive_undos?: number;
    paused_reason?: string | null;
}

export interface StandingOrdersSummary {
    active_count: number;
    total_count: number;
    paused_count: number;
    paused_by_undo: boolean;
    paused_orders: { id: number; name: string; paused_reason?: string | null }[];
}

export interface RadarSettings {
    mode: 'off' | 'shadow' | 'active' | string;
    thresholds: {
        min_ambient_score: number;
        min_contextual_score: number;
        min_push_score: number;
    };
}

export interface RadarResponse {
    action_required: RadarActionItem[];
    resolved_by_aegis: RadarResolvedItem[];
    ambient_briefings: RadarAmbientBriefings;
    standing_orders_summary: StandingOrdersSummary;
    settings?: RadarSettings;
    standing_orders?: RadarStandingOrder[];
}

const TEXT_FIELDS = ['text', 'message', 'body', 'reply_text', 'description', 'summary', 'title'];
const TIME_FIELDS = ['start', 'start_at', 'start_time', 'remind_at', 'when', 'datetime'];

export function flattenStepPayload(step: CompositeStep): Record<string, unknown> {
    if (step.payload && typeof step.payload === 'object') {
        return step.payload;
    }
    const flat: Record<string, unknown> = {};
    for (const [key, value] of Object.entries(step)) {
        if (key === 'kind' || key === 'label' || key === 'index') continue;
        flat[key] = value;
    }
    return flat;
}

export function stepTextKey(step: CompositeStep): string | null {
    const payload = flattenStepPayload(step);
    for (const key of TEXT_FIELDS) {
        if (typeof payload[key] === 'string') return key;
    }
    return null;
}

export function stepTimeKey(step: CompositeStep): string | null {
    const payload = flattenStepPayload(step);
    for (const key of TIME_FIELDS) {
        if (typeof payload[key] === 'string') return key;
    }
    return null;
}

export function isRadarItemExpired(item: RadarActionItem, nowMs: number = Date.now()): boolean {
    if (item.expired) return true;
    if (!item.expires_at) return false;
    const normalized = item.expires_at.includes('T')
        ? item.expires_at
        : `${item.expires_at.replace(' ', 'T')}Z`;
    const parsed = Date.parse(normalized);
    return Number.isFinite(parsed) && parsed <= nowMs;
}
