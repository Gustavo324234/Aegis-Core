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
import { CameraView, useCameraPermissions } from 'expo-camera';
import { Ionicons } from '@expo/vector-icons';

type LoginType = 'orion' | 'local';

// CORE-424: 127.0.0.1 en el celular es el propio teléfono, nunca el servidor Aegis.
const isLoopbackHost = (rawHost: string): boolean => {
  const host = rawHost.toLowerCase().replace(/^\[|\]$/g, '');
  return (
    host === 'localhost' ||
    host === '::1' ||
    host === '0.0.0.0' ||
    /^127\.\d+\.\d+\.\d+$/.test(host)
  );
};

// CORE-424: conservar la ruta (/u/<tenant>) y los parámetros del QR. El token de
// setup se usa como password, no se propaga en la URL base de las API calls.
const scannedBaseUrl = (url: URL): string => {
  const base = new URL(url.toString());
  base.hash = '';
  base.searchParams.delete('setup_token');
  base.searchParams.delete('token');
  const path = base.pathname.replace(/\/+$/, '');
  return `${base.protocol}//${base.host}${path}${base.search}`;
};

const fallbackToLocalAlert = (message: string, onFallback: () => void) => {
  Alert.alert('Sin acceso remoto', message, [
    { text: 'Entendido', style: 'cancel' },
    { text: 'Ir a LOCAL IP', onPress: onFallback },
  ]);
};

export default function LoginScreen() {
  const router = useRouter();
  const { loginSuccess } = useAuthStore();

  const [loginType, setLoginType] = useState<LoginType>('orion');
  const [orionId, setOrionId] = useState('');
  // URL remota escaneada: se usa tal cual (con /u/<tenant> y query), sin
  // reconstruir dominios Orion que puedan no existir.
  const [scannedServerUrl, setScannedServerUrl] = useState<string | null>(null);
  
  // Local Satellite state
  const [serverUrl, setServerUrl] = useState('http://');
  const [email, setEmail] = useState('');
  
  // Shared state
  const [password, setPassword] = useState('');
  const [isLoading, setIsLoading] = useState(false);
  const [showPassword, setShowPassword] = useState(false);
  const [permission, requestPermission] = useCameraPermissions();
  const [showScanner, setShowScanner] = useState(false);

  useEffect(() => {
    // Load last used server URL
    secureStorage.getServerUrl().then((url) => {
      if (!url) return;
      if (url.includes('.orioncrea.com')) {
        setLoginType('orion');
        setScannedServerUrl(url);
        const cleanHost = url.split('://').pop()?.split('/')[0].split('.')[0] || '';
        setOrionId(cleanHost);
      } else {
        setLoginType('local');
        setServerUrl(url);
      }
    });
  }, []);

  const handleLogin = async () => {
    let targetServerUrl = serverUrl.trim();
    let targetEmail = email.trim();

    if (loginType === 'orion') {
      if (!orionId.trim() && !scannedServerUrl) {
        Alert.alert('Error', 'Please enter your Orion ID');
        return;
      }
      // CORE-424: si vino del QR usamos esa URL exacta; no inventamos dominios.
      targetServerUrl =
        scannedServerUrl || `https://${orionId.trim().toLowerCase()}.aegis.orioncrea.com`;
      targetEmail = 'admin';
    }

    if (
      targetServerUrl === 'http://' ||
      targetServerUrl === 'https://' ||
      !targetServerUrl ||
      !targetEmail ||
      !password
    ) {
      Alert.alert('Error', 'Please fill in all fields');
      return;
    }

    setIsLoading(true);
    try {
      const response = await bffClient.login(targetServerUrl, targetEmail, password);
      
      await loginSuccess({
        sessionKey: response.session_key,
        tenantId: response.tenant_id,
        serverUrl: targetServerUrl,
      });

      router.replace('/(main)/chat');
    } catch (error: any) {
      console.error('Login error:', error);
      const detail = error?.message || 'Unknown error';
      const message = detail === 'AUTH_FAILURE' ? 'Invalid credentials' : detail;
      if (loginType === 'orion') {
        fallbackToLocalAlert(
          `${message}\n\nEl host Orion no responde o no es un relay público verificado. No se generó ningún dominio nuevo.\n\nUsá LOCAL IP con la dirección http://<IP-de-la-PC>:8090 en la misma Wi-Fi.`,
          () => {
            setLoginType('local');
            setScannedServerUrl(null);
          },
        );
      } else {
        const hint = /Network request failed|Failed to fetch/i.test(message)
          ? '\n\nVerificá que el APK habilite HTTP claro, que el celular esté en la misma Wi-Fi y que /health cargue en el navegador del teléfono.'
          : '';
        Alert.alert('Login Failed', `${message}${hint}`);
      }
    } finally {
      setIsLoading(false);
    }
  };

  const handleScanPress = async () => {
    if (!permission?.granted) {
      const res = await requestPermission();
      if (!res.granted) {
        Alert.alert('Permission required', 'Camera access is needed to scan the QR code');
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
      Alert.alert('Invalid QR', 'The scanned code is not a valid URL');
      return;
    }
    if (url.protocol !== 'http:' && url.protocol !== 'https:') {
      Alert.alert('Invalid QR', 'The scanned QR must be an http:// or https:// URL');
      return;
    }

    const host = url.hostname.toLowerCase();
    const setupToken =
      url.searchParams.get('setup_token') || url.searchParams.get('token') || '';
    // CORE-424: conservar ruta (/u/<tenant>) y query; quitar sólo el token secreto.
    const targetServer = scannedBaseUrl(url);
    const pathTenant = url.pathname.match(/^\/u\/([^/]+)/)?.[1];
    let targetEmail = '';
    if (pathTenant) {
      try {
        targetEmail = decodeURIComponent(pathTenant);
      } catch {
        targetEmail = pathTenant;
      }
    }

    if (isLoopbackHost(host)) {
      setLoginType('local');
      setServerUrl('');
      setScannedServerUrl(null);
      fallbackToLocalAlert(
        `El QR apunta a ${host} (loopback): desde el celular esa dirección es el propio teléfono, no el servidor Aegis. Usá la IP LAN que muestra la web (por ejemplo http://192.168.1.8:8090) en la pestaña LOCAL IP.`,
        () => setLoginType('local'),
      );
      return;
    }

    if (host.endsWith('.orioncrea.com')) {
      setLoginType('orion');
      setOrionId(host.split('.')[0]);
      setScannedServerUrl(targetServer);
    } else {
      setLoginType('local');
      setServerUrl(targetServer);
      setScannedServerUrl(null);
    }
    setEmail(host.endsWith('.orioncrea.com') ? 'admin' : targetEmail);
    if (setupToken) setPassword(setupToken);

    if (setupToken) {
      setIsLoading(true);
      try {
        const loginEmail = host.endsWith('.orioncrea.com') ? 'admin' : targetEmail;
        const response = await bffClient.login(targetServer, loginEmail, setupToken);
        
        await loginSuccess({
          sessionKey: response.session_key,
          tenantId: response.tenant_id,
          serverUrl: targetServer,
        });

        router.replace('/(main)/chat');
      } catch (error: any) {
        console.error('QR Auto-Login error:', error);
        const detail = error?.message || 'Unknown error';
        const message = detail === 'AUTH_FAILURE' ? 'Invalid QR token' : detail;
        if (host.endsWith('.orioncrea.com')) {
          fallbackToLocalAlert(
            `${message}\n\nEl host Orion del QR no respondió; no hay un relay público verificado. Usá LOCAL IP con la IP de la PC en la misma Wi-Fi.`,
            () => {
              setLoginType('local');
              setScannedServerUrl(null);
            },
          );
        } else {
          Alert.alert('Auto-Pairing Failed', message);
        }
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

        {/* Tab Selection */}
        <View style={styles.tabContainer}>
          <TouchableOpacity
            style={[styles.tabButton, loginType === 'orion' && styles.tabButtonActive]}
            onPress={() => setLoginType('orion')}
          >
            <Text style={[styles.tabText, loginType === 'orion' && styles.tabTextActive]}>AEGIS CONNECT</Text>
          </TouchableOpacity>
          <TouchableOpacity
            style={[styles.tabButton, loginType === 'local' && styles.tabButtonActive]}
            onPress={() => setLoginType('local')}
          >
            <Text style={[styles.tabText, loginType === 'local' && styles.tabTextActive]}>LOCAL IP</Text>
          </TouchableOpacity>
        </View>

        <View style={styles.form}>
          <TouchableOpacity 
            style={styles.qrBannerButton}
            onPress={handleScanPress}
          >
            <Ionicons name="qr-code" size={24} color="#000" />
            <Text style={styles.qrBannerButtonText}>PAIR WITH SERVER QR</Text>
          </TouchableOpacity>

          {loginType === 'orion' ? (
            <View>
              <Text style={styles.label}>Orion ID</Text>
              <View style={styles.inputContainerOrion}>
                <TextInput
                  style={styles.inputOrion}
                  value={orionId}
                  onChangeText={(text) => {
                    setOrionId(text);
                    setScannedServerUrl(null);
                  }}
                  placeholder="username"
                  placeholderTextColor="#444"
                  autoCapitalize="none"
                  autoCorrect={false}
                />
                <Text style={styles.domainSuffix}>.aegis.orioncrea.com</Text>
              </View>
              <Text style={styles.hintText}>
                El host público debe responder de verdad. Si falla, la app ofrece LOCAL IP; no se inventa ningún dominio.
              </Text>
            </View>
          ) : (
            <View>
              <Text style={styles.label}>Server URL</Text>
              <View style={styles.inputWithAction}>
                <TextInput
                  style={styles.inputInner}
                  value={serverUrl}
                  onChangeText={setServerUrl}
                  placeholder="http://192.168.1.x:8000"
                  placeholderTextColor="#444"
                  autoCapitalize="none"
                  autoCorrect={false}
                  keyboardType="url"
                />
                <TouchableOpacity 
                  onPress={handleScanPress} 
                  style={styles.qrButton}
                  activeOpacity={0.7}
                >
                  <Ionicons name="qr-code-outline" size={20} color="#00E5CC" />
                  <Text style={styles.qrButtonText}>SCAN</Text>
                </TouchableOpacity>
              </View>

              <Text style={styles.label}>Email / Tenant ID</Text>
              <TextInput
                style={styles.input}
                value={email}
                onChangeText={setEmail}
                placeholder="admin@aegis"
                placeholderTextColor="#666"
                autoCapitalize="none"
                autoCorrect={false}
                keyboardType="email-address"
              />
            </View>
          )}

          <Text style={styles.label}>{loginType === 'orion' ? 'Orion Token / Password' : 'Password'}</Text>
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
            <TouchableOpacity 
              onPress={() => setShowPassword(!showPassword)}
              style={styles.toggle}
            >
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
              <Text style={styles.buttonText}>CONNECT TO CITADEL</Text>
            )}
          </TouchableOpacity>

          <TouchableOpacity
            style={styles.secondaryButton}
            onPress={() => router.push('/(auth)/cloud-setup')}
          >
            <Text style={styles.secondaryButtonText}>USE CLOUD MODE (API KEYS)</Text>
          </TouchableOpacity>
        </View>

        <Text style={styles.footer}>AEGIS OS v2.3 • SECURE ENCLAVE</Text>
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
          <TouchableOpacity 
            style={styles.closeScanner} 
            onPress={() => setShowScanner(false)}
          >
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
  tabContainer: { flexDirection: 'row', backgroundColor: '#0A0A0A', borderRadius: 8, borderWidth: 1, borderColor: '#1A1A1A', padding: 4, marginBottom: 24 },
  tabButton: { flex: 1, paddingVertical: 12, alignItems: 'center', borderRadius: 6 },
  tabButtonActive: { backgroundColor: '#7C6FE0' },
  tabText: { color: '#666', fontSize: 10, fontWeight: '900', letterSpacing: 1 },
  tabTextActive: { color: '#FFF' },
  form: { width: '100%' },
  label: { color: '#AAA', fontSize: 12, marginBottom: 8, fontWeight: '600', textTransform: 'uppercase' },
  input: { backgroundColor: '#111', borderWidth: 1, borderColor: '#333', borderRadius: 8, color: '#FFF', padding: 16, marginBottom: 20, fontSize: 16 },
  inputContainerOrion: { flexDirection: 'row', alignItems: 'center', backgroundColor: '#111', borderWidth: 1, borderColor: '#333', borderRadius: 8, marginBottom: 20, overflow: 'hidden' },
  inputOrion: { flex: 1, color: '#FFF', padding: 16, fontSize: 16, textAlign: 'right' },
  domainSuffix: { color: '#666', paddingRight: 16, fontSize: 14, fontWeight: '600' },
  hintText: { color: '#8A8570', fontSize: 10, marginTop: -12, marginBottom: 20, lineHeight: 14 },
  passwordContainer: { flexDirection: 'row', alignItems: 'center', backgroundColor: '#111', borderWidth: 1, borderColor: '#333', borderRadius: 8, marginBottom: 24 },
  toggle: { paddingHorizontal: 16 },
  toggleText: { color: '#7C6FE0', fontSize: 10, fontWeight: 'bold' },
  button: { backgroundColor: '#00E5CC', padding: 18, borderRadius: 8, alignItems: 'center', marginTop: 8 },
  buttonDisabled: { opacity: 0.6 },
  buttonText: { color: '#000', fontWeight: '900', fontSize: 14, letterSpacing: 1 },
  secondaryButton: { marginTop: 20, padding: 12, alignItems: 'center' },
  secondaryButtonText: { color: '#7C6FE0', fontSize: 13, fontWeight: '600' },
  footer: { color: '#333', fontSize: 10, textAlign: 'center', marginTop: 48, letterSpacing: 1 },
  qrBannerButton: { flexDirection: 'row', backgroundColor: '#00E5CC', padding: 16, borderRadius: 12, alignItems: 'center', justifyContent: 'center', gap: 12, marginBottom: 24, shadowColor: '#00E5CC', shadowOffset: { width: 0, height: 4 }, shadowOpacity: 0.3, shadowRadius: 8, elevation: 5 },
  qrBannerButtonText: { color: '#000', fontWeight: '900', fontSize: 14, letterSpacing: 1 },
  inputWithAction: { flexDirection: 'row', alignItems: 'center', backgroundColor: '#111', borderWidth: 1, borderColor: '#333', borderRadius: 8, marginBottom: 20, overflow: 'hidden' },
  inputInner: { flex: 1, color: '#FFF', padding: 16, fontSize: 16 },
  qrButton: { flexDirection: 'row', paddingHorizontal: 16, backgroundColor: '#1A1A1A', borderLeftWidth: 1, borderLeftColor: '#333', justifyContent: 'center', alignItems: 'center', gap: 8 },
  qrButtonText: { color: '#00E5CC', fontSize: 10, fontWeight: '900', letterSpacing: 1 },
  scannerOverlay: { ...StyleSheet.absoluteFillObject, backgroundColor: '#000', zIndex: 1000 },
  scannerHeader: { position: 'absolute', top: 60, left: 0, right: 0, alignItems: 'center', zIndex: 1001 },
  scannerTitle: { color: '#00E5CC', fontSize: 14, fontWeight: '900', letterSpacing: 2, textShadowColor: 'rgba(0,0,0,0.5)', textShadowOffset: { width: 0, height: 2 }, textShadowRadius: 4 },
  scannerFrame: { position: 'absolute', top: '25%', left: '10%', right: '10%', height: '40%', borderWidth: 0, alignItems: 'center', justifyContent: 'center' },
  scannerCornerTL: { position: 'absolute', top: 0, left: 0, width: 40, height: 40, borderTopWidth: 4, borderLeftWidth: 4, borderColor: '#00E5CC' },
  scannerCornerTR: { position: 'absolute', top: 0, right: 0, width: 40, height: 40, borderTopWidth: 4, borderRightWidth: 4, borderColor: '#00E5CC' },
  scannerCornerBL: { position: 'absolute', bottom: 0, left: 0, width: 40, height: 40, borderBottomWidth: 4, borderLeftWidth: 4, borderColor: '#00E5CC' },
  scannerCornerBR: { position: 'absolute', bottom: 0, right: 0, width: 40, height: 40, borderBottomWidth: 4, borderRightWidth: 4, borderColor: '#00E5CC' },
  closeScanner: { position: 'absolute', bottom: 60, left: 0, right: 0, alignItems: 'center', zIndex: 1001 },
});
