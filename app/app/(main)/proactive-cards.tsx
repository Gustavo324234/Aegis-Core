import React, { useCallback, useEffect, useState } from 'react';
import {
  ActivityIndicator,
  SafeAreaView,
  ScrollView,
  StyleSheet,
  Text,
  TouchableOpacity,
  View,
} from 'react-native';
import { useRouter } from 'expo-router';
import { Ionicons } from '@expo/vector-icons';
import { useAuthStore } from '@/stores/authStore';
import {
  fetchProactiveCards,
  sendCardDecision,
  type ProactiveCard,
} from '@/services/proactiveService';
import {
  loadPendingProactiveCardsCache,
  markCachedCardStatus,
  upsertProactiveCardsCache,
} from '@/services/offlineDb';
import { enqueueCardAction, useSyncStore } from '@/services/syncEngine';

export default function ProactiveCardsScreen() {
  const router = useRouter();
  const { serverUrl, tenantId, sessionKey } = useAuthStore();
  const { isOnline } = useSyncStore();
  const [cards, setCards] = useState<ProactiveCard[]>([]);
  const [loading, setLoading] = useState(true);
  const [busyId, setBusyId] = useState<number | null>(null);

  const loadCards = useCallback(async () => {
    setLoading(true);
    try {
      const cached = await loadPendingProactiveCardsCache().catch(() => []);
      if (cached.length > 0) setCards(cached);

      if (isOnline && serverUrl && tenantId && sessionKey) {
        const remote = await fetchProactiveCards(serverUrl, tenantId, sessionKey);
        await upsertProactiveCardsCache(remote).catch(() => {});
        setCards(remote);
      }
    } catch {
      // keep cached cards when offline
    } finally {
      setLoading(false);
    }
  }, [isOnline, serverUrl, tenantId, sessionKey]);

  useEffect(() => {
    void loadCards();
  }, [loadCards]);

  const handleAction = async (
    proposalId: number,
    action: 'approve' | 'dismiss' | 'snooze',
  ) => {
    setBusyId(proposalId);
    setCards((prev) => prev.filter((c) => c.id !== proposalId));
    try {
      if (!isOnline || !serverUrl || !tenantId || !sessionKey) {
        await enqueueCardAction({ proposal_id: proposalId, action, minutes: 60 });
      } else {
        await sendCardDecision(serverUrl, tenantId, sessionKey, proposalId, action, 60);
        await markCachedCardStatus(
          proposalId,
          action === 'approve' ? 'approved' : action === 'dismiss' ? 'dismissed' : 'pending',
        ).catch(() => {});
      }
    } catch {
      await enqueueCardAction({ proposal_id: proposalId, action, minutes: 60 });
    } finally {
      setBusyId(null);
    }
  };

  return (
    <SafeAreaView style={styles.container}>
      <View style={styles.header}>
        <TouchableOpacity onPress={() => router.back()} style={styles.backBtn}>
          <Text style={styles.back}>←</Text>
        </TouchableOpacity>
        <Text style={styles.title}>PROACTIVE ACTION CARDS</Text>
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
                    disabled={busyId === card.id}
                    onPress={() => void handleAction(card.id, 'approve')}
                    style={styles.approveBtn}
                  >
                    <Text style={styles.approveText}>Aprobar</Text>
                  </TouchableOpacity>
                  <TouchableOpacity
                    disabled={busyId === card.id}
                    onPress={() => void handleAction(card.id, 'snooze')}
                    style={styles.snoozeBtn}
                  >
                    <Text style={styles.snoozeText}>1h</Text>
                  </TouchableOpacity>
                  <TouchableOpacity
                    disabled={busyId === card.id}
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
  emptyBox: { alignItems: 'center', marginTop: 80, gap: 12 },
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
  cardRationale: { color: '#999', fontSize: 12, lineHeight: 18, marginBottom: 14 },
  actionsRow: { flexDirection: 'row', gap: 8 },
  approveBtn: {
    flex: 1,
    backgroundColor: 'rgba(16,185,129,0.2)',
    borderWidth: 1,
    borderColor: 'rgba(16,185,129,0.45)',
    paddingVertical: 10,
    borderRadius: 8,
    alignItems: 'center',
  },
  approveText: { color: '#6EE7B7', fontWeight: 'bold', fontSize: 12 },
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
