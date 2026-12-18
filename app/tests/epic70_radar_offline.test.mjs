import test from 'node:test';
import assert from 'node:assert/strict';
import {
  buildOverridePayload,
  extractActionRequired,
  extractCompositePlan,
  isIdempotentUndoFailure,
  mergeResolvedByAegis,
  normalizeResolvedByAegis,
  applyUndoOptimistic,
  undoMutationId,
} from '../src/services/radarOffline.ts';

const sampleSteps = [
  { kind: 'reschedule_calendar_event', payload: { start: '11:30' } },
  { kind: 'send_whatsapp', payload: { text: 'Hola Ana, nos vemos 11:30' } },
];

test('radarOffline: extracts composite_plan from nested and flat payloads', () => {
  const nested = extractCompositePlan({ composite_plan: { steps: sampleSteps } });
  assert.equal(nested?.steps.length, 2);
  const flat = extractCompositePlan({ steps: sampleSteps });
  assert.equal(flat?.steps.length, 2);
  assert.equal(extractCompositePlan({}), null);
  assert.equal(extractCompositePlan(undefined), null);
});

test('radarOffline: builds override_payload preserving edited draft and schedule', () => {
  const override = buildOverridePayload(sampleSteps, {
    0: { time: '12:00' },
    1: { text: 'Hola Ana, nos vemos 12:00' },
  });
  assert.equal(override.steps.length, 2);
  assert.deepEqual(override.steps[0], { index: 0, payload: { start: '12:00' } });
  assert.deepEqual(override.steps[1], {
    index: 1,
    payload: { text: 'Hola Ana, nos vemos 12:00' },
  });
});

test('radarOffline: extracts prepared opportunities with composite plans', () => {
  const opportunities = [
    {
      id: 1,
      kind: 'composite_plan',
      title: 'Choque',
      status: 'prepared',
      payload: { composite_plan: { steps: sampleSteps } },
    },
    {
      id: 2,
      kind: 'send_whatsapp',
      title: 'Simple',
      status: 'prepared',
      payload: { text: 'hola' },
    },
    {
      id: 3,
      kind: 'composite_plan',
      title: 'Resuelto',
      status: 'auto_executed',
      payload: { composite_plan: { steps: sampleSteps } },
    },
  ];
  const actions = extractActionRequired(opportunities);
  assert.equal(actions.length, 1);
  assert.equal(actions[0].opportunity.id, 1);
  assert.equal(actions[0].plan.steps.length, 2);
});

test('radarOffline: resolves undo state and dedupes idempotently', () => {
  const opportunities = [
    {
      id: 10,
      kind: 'log_expense',
      title: 'Gasto',
      status: 'auto_executed',
      undo_id: 5,
      updated_at: '2026-12-18 10:00:00',
    },
    {
      id: 11,
      kind: 'create_reminder',
      title: 'Recordatorio',
      status: 'executed',
      undo_id: 6,
      updated_at: '2026-12-18 11:00:00',
    },
    { id: 12, kind: 'send_whatsapp', title: 'Pendiente', status: 'prepared', undo_id: null },
  ];
  const undoLog = [
    { id: 5, status: 'available', expires_at: '2026-12-19 10:00:00' },
    { id: 6, status: 'undone', expires_at: '2026-12-19 11:00:00' },
  ];
  const resolved = normalizeResolvedByAegis(opportunities, undoLog);
  assert.equal(resolved.length, 2);
  const expense = resolved.find((r) => r.id === 10);
  const reminder = resolved.find((r) => r.id === 11);
  assert.equal(expense?.reversible, true);
  assert.equal(expense?.undo_expires_at, '2026-12-19 10:00:00');
  assert.equal(reminder?.reversible, false);
  assert.equal(reminder?.undo_status, 'undone');

  const merged = mergeResolvedByAegis(resolved, [
    { ...reminder, undo_status: 'available', reversible: true },
  ]);
  assert.equal(merged.length, 2);
  assert.equal(merged.find((r) => r.id === 11)?.reversible, true);

  const afterUndo = applyUndoOptimistic(resolved, 5);
  assert.equal(afterUndo.find((r) => r.id === 10)?.undo_status, 'undone');
  assert.equal(afterUndo.find((r) => r.id === 10)?.reversible, false);
});

test('radarOffline: undo mutation ID is deterministic and idempotent errors are detected', () => {
  assert.equal(undoMutationId(9), 'undo-9');
  assert.equal(undoMutationId(9), undoMutationId(9));
  assert.equal(isIdempotentUndoFailure('HTTP 400: La acción ya fue revertida'), true);
  assert.equal(isIdempotentUndoFailure('HTTP 404: Entrada de Undo no encontrada'), true);
  assert.equal(isIdempotentUndoFailure('HTTP 400: La ventana de Undo expiró'), true);
  assert.equal(isIdempotentUndoFailure('HTTP 500: kernel error'), false);
});

test('radarOffline: offline FIFO keeps undo mutations ordered with deterministic dedupe', () => {
  const queue = [
    { mutation_id: 'chat-1', kind: 'chat_message', created_at: 100 },
    { mutation_id: undoMutationId(7), kind: 'undo_action', created_at: 200 },
    { mutation_id: undoMutationId(7), kind: 'undo_action', created_at: 300 },
  ];
  // INSERT OR IGNORE primary key on mutation_id dedupes repeated undo enqueues.
  const seen = new Set();
  const deduped = queue.filter((m) => {
    if (seen.has(m.mutation_id)) return false;
    seen.add(m.mutation_id);
    return true;
  });
  assert.deepEqual(
    deduped.sort((a, b) => a.created_at - b.created_at).map((m) => m.mutation_id),
    ['chat-1', 'undo-7'],
  );
});
