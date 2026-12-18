import React, { useCallback, useEffect, useState } from 'react';
import {
  ActivityIndicator,
  SafeAreaView,
  ScrollView,
  StyleSheet,
  Text,
  TextInput,
  TouchableOpacity,
  View,
} from 'react-native';
import { useRouter } from 'expo-router';
import { Ionicons } from '@expo/vector-icons';
import { useAuthStore } from '@/stores/authStore';
import {
  fetchProactiveCards,
  fetchRadar,
  sendCardDecision,
  sendUndoAction,
  type ProactiveCard,
} from '@/services/proactiveService';
import {
  loadCachedRadarOpportunities,
  loadCachedResolvedByAegis,
  loadPendingProactiveCardsCache,
  markCachedCardStatus,
  upsertProactiveCardsCache,
  upsertRadarDelta,
} from '@/services/offlineDb';
import {
  applyUndoOptimistic,
  buildOverridePayload,
  extractActionRequired,
  flattenStepPayload,
  isIdempotentUndoFailure,
  stepEditableText,
  stepEditableTime,
  type CompositePlanStep,
  type RadarResolvedItem,
} from '@/services/radarOffline';
import { enqueueCardAction, enqueueUndoAction, useSyncStore } from '@/services/syncEngine';

interface RadarActionCard {
  id: number;
  kind: string;
  title: string;
  rationale?: string;
  status: string;
  proposal_id?: number | null;
  payload?: Record<string, unknown>;
  composite_plan?: { steps: CompositePlanStep[] } | null;
  expires_at?: string | null;
}

export default function ProactiveCardsScreen() {
  const router = useRouter();
  const { serverUrl, tenantId, sessionKey } = useAuthStore();
  const { isOnline } = useSyncStore();
  const [cards, setCards] = useState<ProactiveCard[]>([]);
  const [planActions, setPlanActions] = useState<RadarActionCard[]>([]);
  const [resolved, setResolved] = useState<RadarResolvedItem[]>([]);
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [loading, setLoading] = useState(true);
  const [busyKey, setBusyKey] = useState<string | null>(null);

  const cacheSnapshot = useCallback(async (radar: Awaited<ReturnType<typeof fetchRadar>>) => {
    const actions = radar.action_required as unknown as RadarActionCard[];
    const resolvedItems = radar.resolved_by_aegis as unknown as RadarResolvedItem[];
    const opps = [
      ...actions.map((a) => ({
        id: a.id,
        kind: a.kind,
        title: a.title,
        rationale: a.rationale || '',
        payload: a.payload || {},
        status: a.status,
        delivery_tier: '',
        expires_at: a.expires_at ?? null,
        proposal_id: a.proposal_id ?? null,
        updated_at: '',
      })),
      ...resolvedItems.map((r) => ({
        id: r.id,
        kind: r.kind,
        title: r.title,
        rationale: r.rationale || '',
        payload: {},
        status: r.status,
        undo_id: r.undo_id,
        updated_at: r.updated_at || '',
      })),
    ];
    const undoLog = resolvedItems
      .filter((r) => typeof r.undo_id === 'number')
      .map((r) => ({
        id: r.undo_id as number,
        status: r.undo_status,
        expires_at: r.undo_expires_at ?? null,
      }));
    await upsertRadarDelta(opps, undoLog).catch(() => {});
  }, []);

  const loadCards = useCallback(async () => {
    setLoading(true);
    try {
      const [cachedCards, cachedOpps, cachedResolved] = await Promise.all([
        loadPendingProactiveCardsCache().catch(() => [] as ProactiveCard[]),
        loadCachedRadarOpportunities().catch(() => []),
        loadCachedResolvedByAegis().catch(() => [] as RadarResolvedItem[]),
      ]);
      if (cachedCards.length > 0) setCards(cachedCards);
      const cachedPlans = extractActionRequired(cachedOpps).map(({ opportunity, plan }) => ({
        ...opportunity,
        composite_plan: plan,
      })) as RadarActionCard[];
      if (cachedPlans.length > 0 || !isOnline) setPlanActions(cachedPlans);
      if (cachedResolved.length > 0 || !isOnline) setResolved(cachedResolved);

      if (isOnline && serverUrl && tenantId && sessionKey) {
        const remote = await fetchProactiveCards(serverUrl, tenantId, sessionKey);
        await upsertProactiveCardsCache(remote).catch(() => {});
        setCards(remote);
        const radar = await fetchRadar(serverUrl, tenantId, sessionKey);
        setPlanActions(radar.action_required as unknown as RadarActionCard[]);
        setResolved(radar.resolved_by_aegis as unknown as RadarResolvedItem[]);
        await cacheSnapshot(radar);
      }
    } catch {
      // keep cached data when offline
    } finally {
      setLoading(false);
    }
  }, [isOnline, serverUrl, tenantId, sessionKey, cacheSnapshot]);

  useEffect(() => {
    void loadCards();
  }, [loadCards]);

  const handleAction = async (
    proposalId: number,
    action: 'approve' | 'dismiss' | 'snooze',
  ) => {
    setBusyKey(`card-${proposalId}`);
    setCards((prev) => prev.filter((c) => c.id !== proposalId));
    try {
      if (!isOnline || !serverUrl || !tenantId || !sessionKey) {
        await enqueueCardAction({ proposal_id: proposalId, action, minutes: 60 });
      } else {
        try {
          await sendCardDecision(serverUrl, tenantId, sessionKey, proposalId, action, 60);
          await markCachedCardStatus(
            proposalId,
            action === 'approve' ? 'approved' : action === 'dismiss' ? 'dismissed' : 'pending',
          ).catch(() => {});
        } catch {
          await enqueueCardAction({ proposal_id: proposalId, action, minutes: 60 });
        }
      }
    } finally {
      setBusyKey(null);
    }
  };

  const handleApprovePlan = async (item: RadarActionCard) => {
    const proposalId = typeof item.proposal_id === 'number' ? item.proposal_id : null;
    const steps = item.composite_plan?.steps ?? [];
    if (proposalId === null || steps.length === 0) return;
    setBusyKey(`plan-${item.id}`);
    setPlanActions((prev) => prev.filter((a) => a.id !== item.id));
    try {
      const stepDrafts: Record<number, { text?: string; time?: string }> = {};
      steps.forEach((step, index) => {
        const text = stepEditableText(step);
        const time = stepEditableTime(step);
        stepDrafts[index] = {
          text: drafts[`${item.id}-${index}-text`] ?? text?.value,
          time: drafts[`${item.id}-${index}-time`] ?? time?.value,
        };
      });
      const override = buildOverridePayload(steps, stepDrafts);
      if (!isOnline || !serverUrl || !tenantId || !sessionKey) {
        await enqueueCardAction({
          proposal_id: proposalId,
          action: 'approve',
          override_payload: override,
        });
      } else {
        try {
          await sendCardDecision(serverUrl, tenantId, sessionKey, proposalId, 'approve', 60, override);
        } catch {
          await enqueueCardAction({
            proposal_id: proposalId,
            action: 'approve',
            override_payload: override,
          });
        }
      }
    } finally {
      setBusyKey(null);
    }
  };

  const handleUndo = async (item: RadarResolvedItem) => {
    if (typeof item.undo_id !== 'number' || !item.reversible) return;
    const undoId = item.undo_id;
    setBusyKey(`undo-${undoId}`);
    setResolved((prev) => applyUndoOptimistic(prev, undoId));
    try {
      if (!isOnline || !serverUrl || !tenantId || !sessionKey) {
        await enqueueUndoAction({ undo_id: undoId });
      } else {
        try {
          await sendUndoAction(serverUrl, tenantId, sessionKey, undoId);
        } catch (err) {
          const msg = err instanceof Error ? err.message : '';
          if (!isIdempotentUndoFailure(msg)) {
            await enqueueUndoAction({ undo_id: undoId });
          }
        }
      }
    } finally {
      setBusyKey(null);
    }
  };

  return (
    <SafeAreaView style={styles.container}>
      <View style={styles.header}>
        <TouchableOpacity onPress={() => router.back()} style={styles.backBtn}>
          <Text style={styles.back}>←</Text>
        </TouchableOpacity>
        <Text style={styles.title}>RADAR DE AEGIS</Text>
        <TouchableOpacity onPress={() => void loadCards()} style={styles.refreshBtn}>
          <Ionicons name="refresh" size={18} color="#00E5CC" />
        </TouchableOpacity>
      </View>

      {!isOnline && (
        <View style={styles.offlineBanner}>
          <Text style={styles.offlineText}>
            Sin conexión · Tus decisiones se encolarán y sincronizarán automáticamente.
          </Text>
        </View>
      )}

      {loading ? (
        <View style={styles.center}>
          <ActivityIndicator color="#00E5CC" />
        </View>
      ) : (
        <ScrollView contentContainerStyle={styles.scrollContent}>
          <Text style={styles.sectionTitle}>PLANES PREPARADOS ({planActions.length})</Text>
          {planActions.length === 0 ? (
            <Text style={styles.emptyInline}>No hay planes compuestos esperando tu decisión.</Text>
          ) : (
            planActions.map((item) => {
              const steps = item.composite_plan?.steps ?? [];
              const hasProposal = typeof item.proposal_id === 'number';
              return (
                <View key={`plan-${item.id}`} style={styles.card}>
                  <Text style={styles.cardKind}>PLAN COMPUESTO</Text>
                  <Text style={styles.cardTitle}>{item.title}</Text>
                  {!!item.rationale && <Text style={styles.cardRationale}>{item.rationale}</Text>}
                  {steps.map((step, index) => {
                    const payload = flattenStepPayload(step);
                    const textField = stepEditableText(step);
                    const timeField = stepEditableTime(step);
                    const label = step.label || step.kind;
                    return (
                      <View key={`${step.kind}-${index}`} style={styles.stepBox}>
                        <Text style={styles.stepTitle}>
                          {index + 1}. {label}
                          {payload.amount != null ? ` · $${String(payload.amount)}` : ''}
                        </Text>
                        {textField && (
                          <TextInput
                            style={styles.stepInput}
                            value={drafts[`${item.id}-${index}-text`] ?? textField.value}
                            onChangeText={(value) =>
                              setDrafts((prev) => ({
                                ...prev,
                                [`${item.id}-${index}-text`]: value,
                              }))
                            }
                            multiline
                          />
                        )}
                        {timeField && (
                          <TextInput
                            style={styles.stepInput}
                            value={drafts[`${item.id}-${index}-time`] ?? timeField.value}
                            onChangeText={(value) =>
                              setDrafts((prev) => ({
                                ...prev,
                                [`${item.id}-${index}-time`]: value,
                              }))
                            }
                          />
                        )}
                      </View>
                    );
                  })}
                  <View style={styles.actionsRow}>
                    <TouchableOpacity
                      disabled={!hasProposal || busyKey === `plan-${item.id}`}
                      onPress={() => void handleApprovePlan(item)}
                      style={[styles.approveBtn, !hasProposal && styles.disabledBtn]}
                    >
                      <Text style={styles.approveText}>Ejecutar plan</Text>
                    </TouchableOpacity>
                  </View>
                </View>
              );
            })
          )}

          <Text style={styles.sectionTitle}>RESUELTO POR AEGIS ({resolved.length})</Text>
          {resolved.length === 0 ? (
            <Text style={styles.emptyInline}>Aegis todavía no resolvió nada en silencio.</Text>
          ) : (
            resolved.map((item) => (
              <View key={`resolved-${item.id}`} style={styles.card}>
                <Text style={styles.cardTitle}>{item.title}</Text>
                <Text style={styles.resolvedMeta}>
                  {item.kind} · {item.undo_status === 'undone' ? 'Revertido' : item.undo_status === 'expired' ? 'Undo vencido' : item.status}
                </Text>
                {item.reversible && (
                  <View style={styles.actionsRow}>
                    <TouchableOpacity
                      disabled={busyKey === `undo-${item.undo_id}`}
                      onPress={() => void handleUndo(item)}
                      style={styles.undoBtn}
                    >
                      <Text style={styles.undoText}>Deshacer</Text>
                    </TouchableOpacity>
                  </View>
                )}
              </View>
            ))
          )}

          <Text style={styles.sectionTitle}>PROPUESTAS ({cards.length})</Text>
          {cards.length === 0 ? (
            <View style={styles.emptyBox}>
              <Ionicons name="checkmark-done-circle-outline" size={40} color="#333" />
              <Text style={styles.emptyText}>No tenés propuestas pendientes.</Text>
            </View>
          ) : (
            cards.map((card) => (
              <View key={card.id} style={styles.card}>
                <View style={styles.cardMetaRow}>
                  <Text style={styles.cardKind}>{card.kind.toUpperCase()}</Text>
                  <Text style={styles.cardSensor}>{card.source_sensor || 'chronos'}</Text>
                </View>
                <Text style={styles.cardTitle}>{card.title}</Text>
                {!!card.rationale && <Text style={styles.cardRationale}>{card.rationale}</Text>}
                <View style={styles.actionsRow}>
                  <TouchableOpacity
                    disabled={busyKey === `card-${card.id}`}
                    onPress={() => void handleAction(card.id, 'approve')}
                    style={styles.approveBtn}
                  >
                    <Text style={styles.approveText}>Aprobar</Text>
                  </TouchableOpacity>
                  <TouchableOpacity
                    disabled={busyKey === `card-${card.id}`}
                    onPress={() => void handleAction(card.id, 'snooze')}
                    style={styles.snoozeBtn}
                  >
                    <Text style={styles.snoozeText}>1h</Text>
                  </TouchableOpacity>
                  <TouchableOpacity
                    disabled={busyKey === `card-${card.id}`}
                    onPress={() => void handleAction(card.id, 'dismiss')}
                    style={styles.dismissBtn}
                  >
                    <Text style={styles.dismissText}>Descartar</Text>
                  </TouchableOpacity>
                </View>
              </View>
            ))
          )}
        </ScrollView>
      )}
    </SafeAreaView>
  );
}

const styles = StyleSheet.create({
  container: { flex: 1, backgroundColor: '#050505' },
  header: {
    flexDirection: 'row',
    alignItems: 'center',
    justifyContent: 'space-between',
    padding: 16,
    borderBottomWidth: 1,
    borderBottomColor: '#1A1A1A',
  },
  backBtn: { padding: 8 },
  back: { color: '#7C6FE0', fontSize: 24, fontWeight: '300' },
  title: { color: '#FFF', fontSize: 12, fontWeight: '900', letterSpacing: 2 },
  refreshBtn: { padding: 8 },
  offlineBanner: { backgroundColor: 'rgba(245, 158, 11, 0.14)', padding: 10 },
  offlineText: { color: '#FCD34D', fontSize: 11, textAlign: 'center' },
  center: { flex: 1, justifyContent: 'center', alignItems: 'center' },
  scrollContent: { padding: 16, gap: 12 },
  sectionTitle: { color: '#7C6FE0', fontSize: 10, fontWeight: 'bold', letterSpacing: 1.5, marginTop: 8 },
  emptyInline: { color: '#555', fontSize: 12 },
  emptyBox: { alignItems: 'center', marginTop: 30, gap: 12 },
  emptyText: { color: '#555', fontSize: 13 },
  card: {
    backgroundColor: '#0A0A0A',
    borderRadius: 12,
    borderWidth: 1,
    borderColor: '#1A1A1A',
    padding: 16,
  },
  cardMetaRow: { flexDirection: 'row', justifyContent: 'space-between', marginBottom: 6 },
  cardKind: { color: '#00E5CC', fontSize: 10, fontWeight: 'bold', letterSpacing: 1 },
  cardSensor: { color: '#555', fontSize: 10 },
  cardTitle: { color: '#FFF', fontSize: 15, fontWeight: 'bold', marginBottom: 6 },
  cardRationale: { color: '#999', fontSize: 12, lineHeight: 18, marginBottom: 10 },
  stepBox: {
    backgroundColor: '#111',
    borderRadius: 8,
    borderWidth: 1,
    borderColor: '#222',
    padding: 10,
    marginBottom: 8,
  },
  stepTitle: { color: '#C4B5FD', fontSize: 11, fontWeight: '600', marginBottom: 6 },
  stepInput: {
    backgroundColor: '#050505',
    borderRadius: 6,
    borderWidth: 1,
    borderColor: '#222',
    color: '#EEE',
    fontSize: 12,
    paddingHorizontal: 8,
    paddingVertical: 6,
    marginTop: 4,
  },
  resolvedMeta: { color: '#666', fontSize: 10, marginBottom: 6 },
  actionsRow: { flexDirection: 'row', gap: 8, marginTop: 6 },
  approveBtn: {
    flex: 1,
    backgroundColor: 'rgba(16,185,129,0.2)',
    borderWidth: 1,
    borderColor: 'rgba(16,185,129,0.45)',
    paddingVertical: 10,
    borderRadius: 8,
    alignItems: 'center',
  },
  disabledBtn: { opacity: 0.4 },
  approveText: { color: '#6EE7B7', fontWeight: 'bold', fontSize: 12 },
  undoBtn: {
    flex: 1,
    backgroundColor: 'rgba(245,158,11,0.15)',
    borderWidth: 1,
    borderColor: 'rgba(245,158,11,0.35)',
    paddingVertical: 8,
    borderRadius: 8,
    alignItems: 'center',
  },
  undoText: { color: '#FCD34D', fontWeight: 'bold', fontSize: 12 },
  snoozeBtn: {
    paddingHorizontal: 14,
    backgroundColor: 'rgba(124,111,224,0.12)',
    borderWidth: 1,
    borderColor: 'rgba(124,111,224,0.35)',
    paddingVertical: 10,
    borderRadius: 8,
    alignItems: 'center',
  },
  snoozeText: { color: '#C4B5FD', fontWeight: 'bold', fontSize: 12 },
  dismissBtn: {
    paddingHorizontal: 14,
    backgroundColor: 'rgba(255,255,255,0.05)',
    borderWidth: 1,
    borderColor: '#222',
    paddingVertical: 10,
    borderRadius: 8,
    alignItems: 'center',
  },
  dismissText: { color: '#999', fontSize: 12 },
});
