// CORE-472: lógica pura offline-first del Radar de Aegis (sin React Native)
// para hidratar planes compuestos, resolver Undo y encolar mutaciones FIFO.

export interface CompositePlanStep {
  kind: string;
  label?: string;
  payload?: Record<string, unknown>;
  [key: string]: unknown;
}

export interface CompositePlan {
  steps: CompositePlanStep[];
}

export interface RadarOpportunity {
  id: number;
  kind: string;
  title: string;
  rationale?: string;
  payload?: Record<string, unknown>;
  payload_json?: string;
  status: string;
  delivery_tier?: string;
  expires_at?: string | null;
  undo_id?: number | null;
  updated_at?: string;
  proposal_id?: number | null;
}

export interface RadarUndoEntry {
  id: number;
  opportunity_id?: number | null;
  action_kind?: string;
  status?: string;
  expires_at?: string | null;
  created_at?: string | null;
}

export interface RadarResolvedItem {
  id: number;
  kind: string;
  title: string;
  rationale?: string;
  status: string;
  updated_at?: string;
  undo_id: number | null;
  undo_status: string;
  undo_expires_at: string | null;
  reversible: boolean;
}

const TEXT_FIELDS = ['text', 'message', 'body', 'reply_text', 'description', 'summary', 'title'];
const TIME_FIELDS = ['start', 'start_at', 'start_time', 'remind_at', 'when', 'datetime'];

export function parseOpportunityPayload(opp: RadarOpportunity): Record<string, unknown> {
  if (opp.payload && typeof opp.payload === 'object') return opp.payload;
  if (typeof opp.payload_json === 'string' && opp.payload_json.trim()) {
    try {
      const parsed = JSON.parse(opp.payload_json);
      return parsed && typeof parsed === 'object' ? (parsed as Record<string, unknown>) : {};
    } catch {
      return {};
    }
  }
  return {};
}

export function extractCompositePlan(
  payload: Record<string, unknown> | undefined,
): CompositePlan | null {
  if (!payload) return null;
  const nested = payload.composite_plan;
  if (nested && typeof nested === 'object') {
    const steps = (nested as { steps?: unknown }).steps;
    if (Array.isArray(steps) && steps.length > 0) {
      return { steps: steps as CompositePlanStep[] };
    }
  }
  const direct = payload.steps;
  if (Array.isArray(direct) && direct.length > 0) {
    return { steps: direct as CompositePlanStep[] };
  }
  return null;
}

export function flattenStepPayload(step: CompositePlanStep): Record<string, unknown> {
  if (step.payload && typeof step.payload === 'object') return step.payload;
  const flat: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(step)) {
    if (key === 'kind' || key === 'label' || key === 'index') continue;
    flat[key] = value;
  }
  return flat;
}

export function stepEditableText(step: CompositePlanStep): { key: string; value: string } | null {
  const payload = flattenStepPayload(step);
  for (const key of TEXT_FIELDS) {
    if (typeof payload[key] === 'string') return { key, value: payload[key] as string };
  }
  return null;
}

export function stepEditableTime(step: CompositePlanStep): { key: string; value: string } | null {
  const payload = flattenStepPayload(step);
  for (const key of TIME_FIELDS) {
    if (typeof payload[key] === 'string') return { key, value: payload[key] as string };
  }
  return null;
}

export function buildOverridePayload(
  steps: CompositePlanStep[],
  drafts: Record<number, { text?: string; time?: string }>,
): { steps: { index: number; payload: Record<string, unknown> }[] } {
  return {
    steps: steps.map((step, index) => {
      const patch: Record<string, unknown> = {};
      const draft = drafts[index] ?? {};
      const text = stepEditableText(step);
      const time = stepEditableTime(step);
      if (text && typeof draft.text === 'string') patch[text.key] = draft.text;
      if (time && typeof draft.time === 'string') patch[time.key] = draft.time;
      return { index, payload: patch };
    }),
  };
}

export function undoMutationId(undoId: number): string {
  return `undo-${Math.floor(undoId)}`;
}

export function isIdempotentUndoFailure(message: string): boolean {
  const lower = message.toLowerCase();
  if (lower.includes('ya fue revertida')) return true;
  if (lower.includes('undo no encontrada')) return true;
  if (lower.startsWith('http 404')) return true;
  if (lower.startsWith('http 400') && lower.includes('expi')) return true;
  return false;
}

export function normalizeResolvedByAegis(
  opportunities: RadarOpportunity[],
  undoLog: RadarUndoEntry[],
): RadarResolvedItem[] {
  const undoById = new Map<number, RadarUndoEntry>();
  for (const entry of undoLog) {
    if (typeof entry.id === 'number') undoById.set(entry.id, entry);
  }
  const out: RadarResolvedItem[] = [];
  for (const opp of opportunities) {
    if (opp.status !== 'auto_executed' && opp.status !== 'executed') continue;
    const undo = typeof opp.undo_id === 'number' ? undoById.get(opp.undo_id) : undefined;
    const undoStatus = undo?.status || 'none';
    out.push({
      id: opp.id,
      kind: opp.kind,
      title: opp.title,
      rationale: opp.rationale,
      status: opp.status,
      updated_at: opp.updated_at,
      undo_id: typeof opp.undo_id === 'number' ? opp.undo_id : null,
      undo_status: undoStatus,
      undo_expires_at: undo?.expires_at ?? null,
      reversible: undoStatus === 'available',
    });
  }
  return out;
}

export function mergeResolvedByAegis(
  existing: RadarResolvedItem[],
  incoming: RadarResolvedItem[],
): RadarResolvedItem[] {
  const byId = new Map<number, RadarResolvedItem>();
  for (const item of existing) byId.set(item.id, item);
  for (const item of incoming) byId.set(item.id, item);
  return Array.from(byId.values()).sort((a, b) => b.id - a.id);
}

export function applyUndoOptimistic(
  items: RadarResolvedItem[],
  undoId: number,
): RadarResolvedItem[] {
  return items.map((item) =>
    item.undo_id === undoId
      ? { ...item, undo_status: 'undone', reversible: false }
      : item,
  );
}

export function extractActionRequired(
  opportunities: RadarOpportunity[],
): { opportunity: RadarOpportunity; plan: CompositePlan }[] {
  const out: { opportunity: RadarOpportunity; plan: CompositePlan }[] = [];
  for (const opp of opportunities) {
    if (opp.status !== 'prepared') continue;
    const plan = extractCompositePlan(parseOpportunityPayload(opp));
    if (plan) out.push({ opportunity: opp, plan });
  }
  return out;
}
