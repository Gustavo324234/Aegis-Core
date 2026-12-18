import React, { useState, useEffect } from 'react';
import {
  View,
  Text,
  TextInput,
  TouchableOpacity,
  StyleSheet,
  Image,
  ActivityIndicator,
  KeyboardAvoidingView,
  Platform,
  ScrollView,
  Alert,
} from 'react-native';
import { useRouter } from 'expo-router';
import { useAuthStore } from '@/stores/authStore';
import * as bffClient from '@/services/bffClient';
import * as secureStorage from '@/services/secureStorage';
import {
  assertSafeServerUrl,
  extractQrTenant,
  extractTenantFromUrlPath,
  isLoopbackHost,
  isPrivateLanHost,
  stripSecretsFromScannedUrl,
} from '@/services/urlPolicy';
import { CameraView, useCameraPermissions } from 'expo-camera';
import { Ionicons } from '@expo/vector-icons';

type LoginTab = 'remote' | 'local';

export default function LoginScreen() {
  const router = useRouter();
  const { loginSuccess } = useAuthStore();

  const [loginTab, setLoginTab] = useState<LoginTab>('remote');
  const [remoteUrl, setRemoteUrl] = useState('https://');
  const [localUrl, setLocalUrl] = useState('http://');
  const [tenantInput, setTenantInput] = useState('');
  const [password, setPassword] = useState('');
  const [isLoading, setIsLoading] = useState(false);
  const [showPassword, setShowPassword] = useState(false);
  const [permission, requestPermission] = useCameraPermissions();
  const [showScanner, setShowScanner] = useState(false);

  useEffect(() => {
    Promise.all([
      secureStorage.getServerUrl(),
      secureStorage.getRemoteServerUrl(),
      secureStorage.getLocalServerUrl(),
      secureStorage.getTenantId(),
    ]).then(([active, savedRemote, savedLocal, savedTenant]) => {
      if (savedRemote) setRemoteUrl(savedRemote);
      if (savedLocal) setLocalUrl(savedLocal);
      if (savedTenant) setTenantInput(savedTenant);
      if (active) {
        try {
          const parsed = new URL(active);
          if (isPrivateLanHost(parsed.hostname)) {
            setLoginTab('local');
            setLocalUrl(active);
          } else {
            setLoginTab('remote');
            setRemoteUrl(active);
          }
        } catch {
          // ignore invalid stored URL
        }
      }
    });
  }, []);

  const completeDualLogin = async (
    targetUrl: string,
    targetTenant: string,
    passphrase: string,
  ) => {
    const safeUrl = assertSafeServerUrl(targetUrl, true);
    const response = await bffClient.login(safeUrl, targetTenant, passphrase);
    const info = await bffClient.fetchConnectionInfo(
      safeUrl,
      response.tenant_id,
      response.session_key,
    );
    const discoveredRemote =
      info?.tunnel_status === 'active' && info.tunnel_url ? info.tunnel_url : undefined;
    const discoveredLocal = info?.local_url || undefined;

    await loginSuccess({
      sessionKey: response.session_key,
      tenantId: response.tenant_id,
      serverUrl: safeUrl,
      remoteServerUrl: discoveredRemote ?? (!isPrivateLanHost(new URL(safeUrl).hostname) ? safeUrl : undefined),
      localServerUrl: discoveredLocal ?? (isPrivateLanHost(new URL(safeUrl).hostname) ? safeUrl : undefined),
    });

    router.replace('/(main)/chat');
  };

  const handleLogin = async () => {
    const rawTarget = (loginTab === 'remote' ? remoteUrl : localUrl).trim();
    const derivedTenant = tenantInput.trim() || extractTenantFromUrlPath(rawTarget) || '';

    if (
      !rawTarget ||
      rawTarget === 'http://' ||
      rawTarget === 'https://' ||
      !derivedTenant ||
      !password
    ) {
      Alert.alert('Error', 'Completá la URL del servidor, el Tenant ID y la contraseña.');
      return;
    }

    setIsLoading(true);
    try {
      await completeDualLogin(rawTarget, derivedTenant, password);
    } catch (error: any) {
      const detail = error?.message || 'Error desconocido';
      const message = detail === 'AUTH_FAILURE' ? 'Credenciales inválidas' : detail;
      if (loginTab === 'remote') {
        Alert.alert('Sin acceso remoto', `${message}\n\nPodés reintentar o usar LOCAL IP en la misma Wi-Fi.`, [
          { text: 'Entendido', style: 'cancel' },
          { text: 'Ir a LOCAL IP', onPress: () => setLoginTab('local') },
        ]);
      } else {
        const hint = /Network request failed|Failed to fetch/i.test(message)
          ? '\n\nVerificá que el celular esté en la misma Wi-Fi y que /health cargue en el navegador del teléfono.'
          : '';
        Alert.alert('Error de conexión', `${message}${hint}`);
      }
    } finally {
      setIsLoading(false);
    }
  };

  const handleScanPress = async () => {
    if (!permission?.granted) {
      const res = await requestPermission();
      if (!res.granted) {
        Alert.alert('Permiso requerido', 'Necesitamos acceso a la cámara para escanear el QR.');
        return;
      }
    }
    setShowScanner(true);
  };

  const handleBarCodeScanned = async ({ data }: { data: string }) => {
    setShowScanner(false);

    let url: URL;
    try {
      url = new URL(data.trim());
    } catch {
      Alert.alert('QR inválido', 'El código escaneado no contiene una URL válida.');
      return;
    }
    if (url.protocol !== 'http:' && url.protocol !== 'https:') {
      Alert.alert('QR inválido', 'El QR debe apuntar a una URL http:// o https://.');
      return;
    }

    if (isLoopbackHost(url.hostname)) {
      setLoginTab('local');
      Alert.alert(
        'Dirección loopback detectada',
        `El QR apunta a ${url.hostname}: en el celular esa IP es el propio teléfono. Usá el QR remoto https:// o la IP LAN en LOCAL IP.`,
      );
      return;
    }

    const setupToken = url.searchParams.get('setup_token') || url.searchParams.get('token') || '';
    const cleanedUrl = stripSecretsFromScannedUrl(url);
    let safeScannedUrl: string;
    try {
      safeScannedUrl = assertSafeServerUrl(cleanedUrl, true);
    } catch (err: any) {
      Alert.alert('URL rechazada', err?.message || 'URL insegura.');
      return;
    }

    const parsedSafe = new URL(safeScannedUrl);
    // CORE-467: en QR `/u/<node_id>?tenant=<local_tenant>` el tenant local tiene prioridad.
    const pathTenant = extractQrTenant(data) || '';
    if (isPrivateLanHost(parsedSafe.hostname)) {
      setLoginTab('local');
      setLocalUrl(safeScannedUrl);
    } else {
      setLoginTab('remote');
      setRemoteUrl(safeScannedUrl);
    }
    if (pathTenant) setTenantInput(pathTenant);
    if (setupToken) setPassword(setupToken);

    if (setupToken && pathTenant) {
      setIsLoading(true);
      try {
        await completeDualLogin(safeScannedUrl, pathTenant, setupToken);
      } catch (error: any) {
        const detail = error?.message || 'Error desconocido';
        const message = detail === 'AUTH_FAILURE' ? 'Token QR inválido o expirado' : detail;
        Alert.alert('Error de auto-pairing', message);
      } finally {
        setIsLoading(false);
      }
    }
  };

  return (
    <KeyboardAvoidingView
      behavior={Platform.OS === 'ios' ? 'padding' : 'height'}
      style={styles.container}
    >
      <ScrollView contentContainerStyle={styles.scrollContent}>
        <View style={styles.header}>
          <Image
            source={require('../../Logo/Logoconnombre.png')}
            style={styles.logo}
            resizeMode="contain"
          />
          <Text style={styles.subtitle}>SATELLITE TERMINAL</Text>
        </View>

        <View style={styles.tabContainer}>
          <TouchableOpacity
            style={[styles.tabButton, loginTab === 'remote' && styles.tabButtonActive]}
            onPress={() => setLoginTab('remote')}
          >
            <Text style={[styles.tabText, loginTab === 'remote' && styles.tabTextActive]}>
              AEGIS CONNECT (HTTPS)
            </Text>
          </TouchableOpacity>
          <TouchableOpacity
            style={[styles.tabButton, loginTab === 'local' && styles.tabButtonActive]}
            onPress={() => setLoginTab('local')}
          >
            <Text style={[styles.tabText, loginTab === 'local' && styles.tabTextActive]}>
              LOCAL IP (LAN)
            </Text>
          </TouchableOpacity>
        </View>

        <View style={styles.form}>
          <TouchableOpacity style={styles.qrBannerButton} onPress={handleScanPress}>
            <Ionicons name="qr-code" size={24} color="#000" />
            <Text style={styles.qrBannerButtonText}>ESCANEAR QR DE CONEXIÓN</Text>
          </TouchableOpacity>

          <Text style={styles.label}>
            {loginTab === 'remote' ? 'Relay URL (HTTPS obligatorio)' : 'Server URL (LAN RFC1918)'}
          </Text>
          <View style={styles.inputWithAction}>
            <TextInput
              style={styles.inputInner}
              value={loginTab === 'remote' ? remoteUrl : localUrl}
              onChangeText={loginTab === 'remote' ? setRemoteUrl : setLocalUrl}
              placeholder={
                loginTab === 'remote'
                  ? 'https://connect.tu-dominio.com/u/tavo'
                  : 'http://192.168.1.10:8090'
              }
              placeholderTextColor="#444"
              autoCapitalize="none"
              autoCorrect={false}
              keyboardType="url"
            />
            <TouchableOpacity onPress={handleScanPress} style={styles.qrButton} activeOpacity={0.7}>
              <Ionicons name="qr-code-outline" size={20} color="#00E5CC" />
              <Text style={styles.qrButtonText}>SCAN</Text>
            </TouchableOpacity>
          </View>

          <Text style={styles.label}>Tenant ID</Text>
          <TextInput
            style={styles.input}
            value={tenantInput}
            onChangeText={setTenantInput}
            placeholder="tavo (o se detecta de /u/<tenant>)"
            placeholderTextColor="#666"
            autoCapitalize="none"
            autoCorrect={false}
          />

          <Text style={styles.label}>Password / Setup Token</Text>
          <View style={styles.passwordContainer}>
            <TextInput
              style={[styles.input, { flex: 1, marginBottom: 0 }]}
              value={password}
              onChangeText={setPassword}
              placeholder="••••••••"
              placeholderTextColor="#666"
              secureTextEntry={!showPassword}
              autoCapitalize="none"
            />
            <TouchableOpacity onPress={() => setShowPassword(!showPassword)} style={styles.toggle}>
              <Text style={styles.toggleText}>{showPassword ? 'HIDE' : 'SHOW'}</Text>
            </TouchableOpacity>
          </View>

          <TouchableOpacity
            style={[styles.button, isLoading && styles.buttonDisabled]}
            onPress={handleLogin}
            disabled={isLoading}
          >
            {isLoading ? (
              <ActivityIndicator color="#000" />
            ) : (
              <Text style={styles.buttonText}>CONECTAR A CITADEL</Text>
            )}
          </TouchableOpacity>

          <TouchableOpacity
            style={styles.secondaryButton}
            onPress={() => router.push('/(auth)/cloud-setup')}
          >
            <Text style={styles.secondaryButtonText}>USAR CLOUD MODE (API KEYS)</Text>
          </TouchableOpacity>
        </View>

        <Text style={styles.footer}>AEGIS OS · SECURE ENCLAVE</Text>
      </ScrollView>

      {showScanner && (
        <View style={styles.scannerOverlay}>
          <CameraView
            style={StyleSheet.absoluteFill}
            onBarcodeScanned={handleBarCodeScanned}
            barcodeScannerSettings={{ barcodeTypes: ['qr'] }}
          />
          <View style={styles.scannerHeader}>
            <Text style={styles.scannerTitle}>SCAN CONNECTION QR</Text>
          </View>
          <View style={styles.scannerFrame}>
            <View style={styles.scannerCornerTL} />
            <View style={styles.scannerCornerTR} />
            <View style={styles.scannerCornerBL} />
            <View style={styles.scannerCornerBR} />
          </View>
          <TouchableOpacity style={styles.closeScanner} onPress={() => setShowScanner(false)}>
            <Ionicons name="close-circle" size={64} color="rgba(255,255,255,0.8)" />
          </TouchableOpacity>
        </View>
      )}
    </KeyboardAvoidingView>
  );
}

const styles = StyleSheet.create({
  container: { flex: 1, backgroundColor: '#050505' },
  scrollContent: { flexGrow: 1, justifyContent: 'center', padding: 24 },
  header: { alignItems: 'center', marginBottom: 32 },
  logo: { width: 200, height: 60, marginBottom: 8 },
  subtitle: { color: '#00E5CC', fontSize: 12, letterSpacing: 4, fontWeight: 'bold' },
  tabContainer: {
    flexDirection: 'row',
    backgroundColor: '#0A0A0A',
    borderRadius: 8,
    borderWidth: 1,
    borderColor: '#1A1A1A',
    padding: 4,
    marginBottom: 24,
  },
  tabButton: { flex: 1, paddingVertical: 12, alignItems: 'center', borderRadius: 6 },
  tabButtonActive: { backgroundColor: '#7C6FE0' },
  tabText: { color: '#666', fontSize: 10, fontWeight: '900', letterSpacing: 1 },
  tabTextActive: { color: '#FFF' },
  form: { width: '100%' },
  label: { color: '#AAA', fontSize: 12, marginBottom: 8, fontWeight: '600', textTransform: 'uppercase' },
  input: {
    backgroundColor: '#111',
    borderWidth: 1,
    borderColor: '#333',
    borderRadius: 8,
    color: '#FFF',
    padding: 16,
    marginBottom: 20,
    fontSize: 16,
  },
  passwordContainer: {
    flexDirection: 'row',
    alignItems: 'center',
    backgroundColor: '#111',
    borderWidth: 1,
    borderColor: '#333',
    borderRadius: 8,
    marginBottom: 24,
  },
  toggle: { paddingHorizontal: 16 },
  toggleText: { color: '#7C6FE0', fontSize: 10, fontWeight: 'bold' },
  button: { backgroundColor: '#00E5CC', padding: 18, borderRadius: 8, alignItems: 'center', marginTop: 8 },
  buttonDisabled: { opacity: 0.6 },
  buttonText: { color: '#000', fontWeight: '900', fontSize: 14, letterSpacing: 1 },
  secondaryButton: { marginTop: 20, padding: 12, alignItems: 'center' },
  secondaryButtonText: { color: '#7C6FE0', fontSize: 13, fontWeight: '600' },
  footer: { color: '#333', fontSize: 10, textAlign: 'center', marginTop: 48, letterSpacing: 1 },
  qrBannerButton: {
    flexDirection: 'row',
    backgroundColor: '#00E5CC',
    padding: 16,
    borderRadius: 12,
    alignItems: 'center',
    justifyContent: 'center',
    gap: 12,
    marginBottom: 24,
  },
  qrBannerButtonText: { color: '#000', fontWeight: '900', fontSize: 14, letterSpacing: 1 },
  inputWithAction: {
    flexDirection: 'row',
    alignItems: 'center',
    backgroundColor: '#111',
    borderWidth: 1,
    borderColor: '#333',
    borderRadius: 8,
    marginBottom: 20,
    overflow: 'hidden',
  },
  inputInner: { flex: 1, color: '#FFF', padding: 16, fontSize: 16 },
  qrButton: {
    flexDirection: 'row',
    paddingHorizontal: 16,
    backgroundColor: '#1A1A1A',
    borderLeftWidth: 1,
    borderLeftColor: '#333',
    justifyContent: 'center',
    alignItems: 'center',
    gap: 8,
  },
  qrButtonText: { color: '#00E5CC', fontSize: 10, fontWeight: '900', letterSpacing: 1 },
  scannerOverlay: { ...StyleSheet.absoluteFillObject, backgroundColor: '#000', zIndex: 1000 },
  scannerHeader: { position: 'absolute', top: 60, left: 0, right: 0, alignItems: 'center', zIndex: 1001 },
  scannerTitle: { color: '#00E5CC', fontSize: 14, fontWeight: '900', letterSpacing: 2 },
  scannerFrame: {
    position: 'absolute',
    top: '25%',
    left: '10%',
    right: '10%',
    height: '40%',
    alignItems: 'center',
    justifyContent: 'center',
  },
  scannerCornerTL: { position: 'absolute', top: 0, left: 0, width: 40, height: 40, borderTopWidth: 4, borderLeftWidth: 4, borderColor: '#00E5CC' },
  scannerCornerTR: { position: 'absolute', top: 0, right: 0, width: 40, height: 40, borderTopWidth: 4, borderRightWidth: 4, borderColor: '#00E5CC' },
  scannerCornerBL: { position: 'absolute', bottom: 0, left: 0, width: 40, height: 40, borderBottomWidth: 4, borderLeftWidth: 4, borderColor: '#00E5CC' },
  scannerCornerBR: { position: 'absolute', bottom: 0, right: 0, width: 40, height: 40, borderBottomWidth: 4, borderRightWidth: 4, borderColor: '#00E5CC' },
  closeScanner: { position: 'absolute', bottom: 60, left: 0, right: 0, alignItems: 'center', zIndex: 1001 },
});
