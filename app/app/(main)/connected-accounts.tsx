import React, { useState, useEffect, useCallback } from 'react';
import {
  View,
  Text,
  TouchableOpacity,
  StyleSheet,
  ActivityIndicator,
  Alert,
  ScrollView,
} from 'react-native';
import { useRouter } from 'expo-router';
import { useAuthStore } from '@/stores/authStore';
import { buildUrl } from '@/services/bffClient';
import {
  connectProviderUnified,
  disconnectProvider,
  getOAuthStatus,
  ConnectedAccountStatus,
} from '@/services/oauthService';
import * as WebBrowser from 'expo-web-browser';
import { Ionicons, MaterialCommunityIcons } from '@expo/vector-icons';

const PROVIDERS = [
  {
    id: 'google' as const,
    name: 'Google',
    description: 'YouTube Music · Calendar · Drive · Gmail',
    color: '#4285F4',
    icon: 'google' as const,
  },
  {
    id: 'spotify' as const,
    name: 'Spotify',
    description: 'Reproducción de música · Playlists',
    color: '#1DB954',
    icon: 'spotify' as const,
  },
];

export default function ConnectedAccountsScreen() {
  const router = useRouter();
  const { serverUrl, tenantId, sessionKey } = useAuthStore();
  const [status, setStatus] = useState<Record<string, ConnectedAccountStatus>>({});
  const [loading, setLoading] = useState(true);
  const [busyProvider, setBusyProvider] = useState<'google' | 'spotify' | null>(null);
  const [proactive247, setProactive247] = useState(false);

  const fetchProactiveSettings = useCallback(async () => {
    if (!serverUrl || !tenantId || !sessionKey) return;
    try {
      const res = await fetch(buildUrl(serverUrl, '/api/personal/proactive/settings'), {
        headers: { 'x-citadel-tenant': tenantId, 'x-citadel-key': sessionKey },
      });
      if (res.ok) {
        const data = await res.json();
        setProactive247(Boolean(data.enabled));
      }
    } catch {
      // Silent
    }
  }, [serverUrl, tenantId, sessionKey]);

  const toggleProactive247 = async () => {
    if (!serverUrl || !tenantId || !sessionKey) return;
    const next = !proactive247;
    setProactive247(next);
    try {
      await fetch(buildUrl(serverUrl, '/api/personal/proactive/settings'), {
        method: 'PUT',
        headers: {
          'Content-Type': 'application/json',
          'x-citadel-tenant': tenantId,
          'x-citadel-key': sessionKey,
        },
        body: JSON.stringify({ enabled: next }),
      });
    } catch {
      setProactive247(!next);
    }
  };

  const fetchStatus = useCallback(async () => {
    if (!serverUrl || !tenantId || !sessionKey) return;
    try {
      const s = await getOAuthStatus(serverUrl, tenantId, sessionKey);
      setStatus(s);
    } catch (e) {
      console.warn('Failed to fetch OAuth status:', e);
    } finally {
      setLoading(false);
    }
  }, [serverUrl, tenantId, sessionKey]);

  useEffect(() => {
    void fetchStatus();
    void fetchProactiveSettings();
  }, [fetchStatus, fetchProactiveSettings]);

  const handleOpenWebDashboard = async () => {
    if (!serverUrl) return;
    try {
      await WebBrowser.openBrowserAsync(serverUrl);
    } catch {
      Alert.alert('Error', 'No se pudo abrir el navegador del sistema.');
    }
  };

  const handleConnectUnified = async (providerId: 'google' | 'spotify') => {
    if (!serverUrl || !tenantId || !sessionKey) return;
    setBusyProvider(providerId);
    try {
      const outcome = await connectProviderUnified(serverUrl, tenantId, sessionKey, providerId);
      if (outcome.status === 'cancel') return;
      await fetchStatus();
      Alert.alert(
        'Cuenta vinculada',
        `${providerId === 'spotify' ? 'Spotify' : 'Google'} conectado mediante PKCE sobre HTTPS.`,
      );
    } catch (e: any) {
      Alert.alert(
        'Error al vincular',
        e?.message || 'No se pudo completar la autorización OAuth.',
      );
    } finally {
      setBusyProvider(null);
    }
  };

  const handleDisconnectNative = async (providerId: 'google' | 'spotify') => {
    if (!serverUrl || !tenantId || !sessionKey) return;
    setBusyProvider(providerId);
    try {
      await disconnectProvider(serverUrl, tenantId, sessionKey, providerId);
      await fetchStatus();
    } catch (e: any) {
      Alert.alert('Error', e?.message || 'No se pudo desconectar la cuenta.');
    } finally {
      setBusyProvider(null);
    }
  };

  if (loading) {
    return (
      <View style={styles.center}>
        <ActivityIndicator color="#00E5CC" />
      </View>
    );
  }

  return (
    <ScrollView style={styles.container} contentContainerStyle={styles.scrollContent}>
      <View style={styles.header}>
        <TouchableOpacity onPress={() => router.back()} style={styles.backBtn}>
          <Text style={styles.back}>←</Text>
        </TouchableOpacity>
        <Text style={styles.headerTitle}>VINCULAR SERVICIOS</Text>
      </View>

      <View style={styles.infoBanner}>
        <Ionicons name="shield-checkmark-outline" size={24} color="#00E5CC" />
        <View style={styles.infoBannerTextContainer}>
          <Text style={styles.infoBannerTitle}>OAuth 1-Click Unificado (Orion ID)</Text>
          <Text style={styles.infoBannerDesc}>
            Conectá Google y Spotify en un clic a través de Orion ID sobre HTTPS real. Los tokens se intercambian y cifran directamente en tu enclave Citadel sin pasar por la app ni por el relay.
          </Text>
        </View>
      </View>

      <TouchableOpacity style={styles.primaryWebBtn} onPress={handleOpenWebDashboard}>
        <Ionicons name="open-outline" size={18} color="#000" />
        <Text style={styles.primaryWebBtnText}>ABRIR PANEL WEB DE CONFIGURACIÓN</Text>
      </TouchableOpacity>

      <Text style={styles.sectionLabel}>ESTADO DE LAS INTEGRACIONES</Text>

      {PROVIDERS.map((provider) => {
        const s = status[provider.id];
        const isConnected = s?.connected ?? false;

        return (
          <View
            key={provider.id}
            style={[
              styles.card,
              isConnected && {
                borderColor: provider.color + '40',
                backgroundColor: 'rgba(255,255,255,0.02)',
              },
            ]}
          >
            <View style={styles.cardInfo}>
              <View style={styles.providerHeader}>
                <MaterialCommunityIcons
                  name={provider.icon}
                  size={20}
                  color={provider.color}
                  style={{ marginRight: 8 }}
                />
                <Text style={styles.providerName}>{provider.name}</Text>
              </View>
              <Text style={styles.providerDesc}>{provider.description}</Text>
              {isConnected && s?.email && (
                <Text style={[styles.email, { color: provider.color }]}>
                  ● Conectado como: {s.email}
                </Text>
              )}
            </View>

            <View style={styles.statusBadgeContainer}>
              {busyProvider === provider.id ? (
                <ActivityIndicator color={provider.color} />
              ) : isConnected ? (
                <TouchableOpacity
                  onPress={() => handleDisconnectNative(provider.id)}
                  style={[styles.statusBadge, { borderColor: provider.color + '50' }]}
                >
                  <Text style={[styles.statusBadgeText, { color: provider.color }]}>
                    ACTIVO · DESCONECTAR
                  </Text>
                </TouchableOpacity>
              ) : (
                <TouchableOpacity
                  onPress={() => handleConnectUnified(provider.id)}
                  style={[styles.configureBtn, { borderColor: provider.color + '80' }]}
                >
                  <Text style={[styles.configureBtnText, { color: provider.color }]}>CONECTAR</Text>
                </TouchableOpacity>
              )}
            </View>
          </View>
        );
      })}

      <Text style={styles.sectionLabel}>ASISTENTE 24/7</Text>
      <View style={styles.card}>
        <View style={styles.cardInfo}>
          <Text style={styles.providerName}>Modo 24/7 Proactivo</Text>
          <Text style={styles.providerDesc}>
            Mantiene recordatorios, vigilancias y avisos push zero-knowledge activos en segundo plano.
          </Text>
        </View>
        <TouchableOpacity
          onPress={toggleProactive247}
          style={[
            styles.configureBtn,
            proactive247 && { borderColor: '#10B981', backgroundColor: 'rgba(16,185,129,0.12)' },
          ]}
        >
          <Text style={[styles.configureBtnText, proactive247 && { color: '#10B981' }]}>
            {proactive247 ? 'ACTIVO' : 'ACTIVAR'}
          </Text>
        </TouchableOpacity>
      </View>

      <Text style={styles.footerInfo}>
        La vinculación se sincroniza automáticamente entre la Web UI y tu terminal móvil.
      </Text>
    </ScrollView>
  );
}

const styles = StyleSheet.create({
  container: { flex: 1, backgroundColor: '#050505' },
  scrollContent: { padding: 24, paddingBottom: 48 },
  center: { flex: 1, backgroundColor: '#050505', justifyContent: 'center', alignItems: 'center' },
  header: { flexDirection: 'row', alignItems: 'center', marginBottom: 24 },
  backBtn: { padding: 8, marginRight: 12 },
  back: { color: '#7C6FE0', fontSize: 24, fontWeight: '300' },
  headerTitle: { color: '#FFF', fontSize: 13, fontWeight: '900', letterSpacing: 2 },
  infoBanner: {
    flexDirection: 'row',
    backgroundColor: '#0F0D1A',
    padding: 16,
    borderRadius: 12,
    borderWidth: 1,
    borderColor: '#7C6FE033',
    marginBottom: 24,
    gap: 14,
  },
  infoBannerTextContainer: { flex: 1 },
  infoBannerTitle: { color: '#00E5CC', fontSize: 13, fontWeight: 'bold', marginBottom: 4 },
  infoBannerDesc: { fontSize: 12, color: 'rgba(255,255,255,0.6)', lineHeight: 18 },
  primaryWebBtn: {
    flexDirection: 'row',
    backgroundColor: '#00E5CC',
    padding: 16,
    borderRadius: 8,
    alignItems: 'center',
    justifyContent: 'center',
    gap: 8,
    marginBottom: 32,
  },
  primaryWebBtnText: { color: '#000', fontWeight: '900', fontSize: 12, letterSpacing: 1 },
  sectionLabel: { color: '#555', fontSize: 10, fontWeight: 'bold', letterSpacing: 1, marginBottom: 16 },
  card: {
    flexDirection: 'row',
    alignItems: 'center',
    justifyContent: 'space-between',
    backgroundColor: '#0A0A0A',
    borderRadius: 12,
    borderWidth: 1,
    borderColor: '#1A1A1A',
    padding: 16,
    marginBottom: 12,
  },
  cardInfo: { flex: 1, marginRight: 12 },
  providerHeader: { flexDirection: 'row', alignItems: 'center', marginBottom: 6 },
  providerName: { fontSize: 15, fontWeight: 'bold', color: '#fff' },
  providerDesc: { fontSize: 11, color: 'rgba(255,255,255,0.4)', lineHeight: 16 },
  email: { fontSize: 11, marginTop: 8, fontWeight: '600' },
  statusBadgeContainer: { marginLeft: 8 },
  statusBadge: {
    paddingHorizontal: 12,
    paddingVertical: 6,
    borderRadius: 20,
    borderWidth: 1,
    backgroundColor: 'rgba(255,255,255,0.02)',
  },
  statusBadgeText: { fontSize: 10, fontWeight: 'bold', letterSpacing: 1 },
  configureBtn: {
    paddingHorizontal: 12,
    paddingVertical: 8,
    borderRadius: 6,
    borderWidth: 1,
    borderColor: '#7C6FE050',
    backgroundColor: 'rgba(124, 111, 224, 0.05)',
  },
  configureBtnText: { color: '#7C6FE0', fontSize: 10, fontWeight: 'bold', letterSpacing: 1 },
  footerInfo: { color: '#333', fontSize: 11, textAlign: 'center', marginTop: 32, lineHeight: 18 },
});
