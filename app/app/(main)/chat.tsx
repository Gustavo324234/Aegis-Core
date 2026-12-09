import React, { useState, useEffect, useRef, useCallback } from 'react';
import type { ChatMessage } from '@/types/chat';
import {
  View,
  Text,
  TextInput,
  FlatList,
  TouchableOpacity,
  StyleSheet,
  KeyboardAvoidingView,
  Platform,
  SafeAreaView,
  ActivityIndicator,
  StatusBar,
  Alert,
} from 'react-native';
import { useRouter } from 'expo-router';
import { useAuthStore } from '@/stores/authStore';
import { useChatStore } from '@/stores/chatStore';
import { useSettingsStore } from '@/stores/settingsStore';
import * as bffClient from '@/services/bffClient';
import * as cloudRouter from '@/services/cloudRouter';
import * as voiceService from '@/services/voiceService';
import { registerDevicePushIfSupported } from '@/services/notificationService';
import { fetchProactiveCards } from '@/services/proactiveService';
import { loadPendingProactiveCardsCache } from '@/services/offlineDb';
import {
  drainOutboxAndPullDelta,
  enqueueOfflineChatMessage,
  startConnectivityMonitor,
  useSyncStore,
} from '@/services/syncEngine';
import {
  consumeAssistLaunchTrigger,
  consumePendingVoiceCommand,
} from '@/services/aegisAssistantNative';
import * as DocumentPicker from 'expo-document-picker';
import * as FileSystem from 'expo-file-system';
import { Ionicons, MaterialCommunityIcons } from '@expo/vector-icons';
import ModeSelector from '@/components/ModeSelector';
import ChatBubble from '@/components/ChatBubble';
import VoiceButton from '@/components/VoiceButton';
import MusicPlayer from '@/components/MusicPlayer';
import { useMusicStore } from '@/stores/musicStore';
import { nanoid } from 'nanoid/non-secure';
import { TRANSLATIONS } from '@/constants/i18n';

const TypedFlatList = FlatList as unknown as React.ComponentType<any>;

export default function ChatScreen() {
  const router = useRouter();
  const { serverUrl, tenantId, sessionKey, logout, mode } = useAuthStore();
  const {
    messages,
    isStreaming,
    isProcessingTool,
    isConversationMode,
    error,
    hydrateFromSqlite,
    addUserMessage,
    markMessageSyncStatus,
    mergeServerDeltaMessages,
    startAssistantMessage,
    appendToken,
    finalizeMessage,
    setConversationMode,
    setError,
    clearError,
  } = useChatStore();
  const { isOnline, isSyncing, pendingCount } = useSyncStore();
  const [pendingCardCount, setPendingCardCount] = useState(0);

  const { selectedProviderId, selectedModel, language, userGender, personaTone } = useSettingsStore();
  const t = TRANSLATIONS[language];

  const [inputText, setInputText] = useState('');
  const [pendingImages, setPendingImages] = useState<{ mime_type: string; data_base64: string; name?: string }[]>([]);
  const [isListening, setIsListening] = useState(false);
  const [sirenEngine, setSirenEngine] = useState<string | null>(null);
  const [isUploading, setIsUploading] = useState(false);
  const [showModeSelector, setShowModeSelector] = useState(false);
  
  const wsRef = useRef<WebSocket | null>(null);
  const sirenWsRef = useRef<WebSocket | null>(null);
  const flatListRef = useRef<FlatList<ChatMessage>>(null);
  const hasReceivedMessage = useRef(false);

  // Siren Bridge
  useEffect(() => {
    if (mode === 'cloud' || !serverUrl || !tenantId || !sessionKey) {
      if (sirenWsRef.current) {
        sirenWsRef.current.close(1000);
        sirenWsRef.current = null;
      }
      setSirenEngine(null);
      return;
    }

    const sirenWs = voiceService.connectSiren(
      serverUrl,
      tenantId,
      sessionKey,
      (audioData) => {
        console.log('[Siren] Received audio chunk:', audioData.byteLength);
      },
      (event) => {
        if (event.event_type === 'TTS_AUDIO') {
          setSirenEngine(event.engine_id || 'Voxtral (Local)');
        }
      },
      (err) => console.warn('[Siren Bridge] Error:', err)
    );

    sirenWsRef.current = sirenWs;

    return () => {
      if (sirenWsRef.current) sirenWsRef.current.close(1000);
    };
  }, [mode, serverUrl, tenantId, sessionKey]);

  const triggerSync = useCallback(() => {
    void drainOutboxAndPullDelta(
      { serverUrl, tenantId, sessionKey },
      {
        sendWsChat: (prompt, taskType, images, clientMsgId) => {
          if (wsRef.current && wsRef.current.readyState === WebSocket.OPEN) {
            bffClient.sendChatMessage(wsRef.current, prompt, taskType, images, clientMsgId);
            return true;
          }
          return false;
        },
        onDeltaMessages: (delta) => mergeServerDeltaMessages(delta),
        onDeltaCards: (cards) => setPendingCardCount(cards.filter((c) => c.status === 'pending').length),
      },
    );
  }, [serverUrl, tenantId, sessionKey, mergeServerDeltaMessages]);

  useEffect(() => {
    void hydrateFromSqlite();
    void loadPendingProactiveCardsCache()
      .then((c) => setPendingCardCount(c.length))
      .catch(() => {});
  }, [hydrateFromSqlite]);

  useEffect(() => {
    return startConnectivityMonitor(triggerSync);
  }, [triggerSync]);

  useEffect(() => {
    if (mode !== 'cloud' && serverUrl && tenantId && sessionKey) {
      void registerDevicePushIfSupported({ serverUrl, tenantId, sessionKey });
      void fetchProactiveCards(serverUrl, tenantId, sessionKey)
        .then((c) => setPendingCardCount(c.length))
        .catch(() => {});
    }
  }, [mode, serverUrl, tenantId, sessionKey]);

  useEffect(() => {
    if (mode === 'cloud') {
      if (wsRef.current) {
        wsRef.current.close(1000, 'Switched to cloud mode');
        wsRef.current = null;
      }
      return;
    }

    if (!serverUrl || !tenantId || !sessionKey) {
      router.replace('/(auth)/login');
      return;
    }

    const ws = bffClient.connectChat(serverUrl, tenantId, sessionKey, {
      onToken: (token) => {
        hasReceivedMessage.current = true;
        appendToken(token);
      },
      onDone: () => {
        finalizeMessage();
        const lastMsg = useChatStore.getState().messages.at(-1);
        if (isConversationMode && lastMsg?.role === 'assistant') {
          voiceService.speak(lastMsg.content, language === 'es' ? 'es-ES' : 'en-US', () => {
            if (useChatStore.getState().isConversationMode) toggleVoice();
          });
        }
      },
      onProactiveCard: () => {
        setPendingCardCount((n) => n + 1);
      },
      onMusicPlay: (musicData) => {
        const { playTrack } = useMusicStore.getState();
        if (musicData.video_id) {
          playTrack({
            videoId: musicData.video_id,
            title: musicData.title || 'Unknown',
            channel: musicData.channel || 'YouTube',
            thumbnail: musicData.thumbnail || '',
            provider: 'youtube',
          });
        } else if (musicData.track_id || musicData.track_uri) {
          playTrack({
            videoId: musicData.track_id || musicData.track_uri || '',
            title: musicData.title || 'Unknown',
            channel: musicData.channel || 'Spotify',
            thumbnail: musicData.thumbnail || '',
            provider: 'spotify',
          });
        }
      },
      onMusicControl: (ctrl) => {
        const { setPlaying, setVolume, closePlayer } = useMusicStore.getState();
        switch (ctrl.action) {
          case 'pause':
            setPlaying(false);
            break;
          case 'resume':
            setPlaying(true);
            break;
          case 'stop':
            closePlayer();
            break;
          case 'volume': {
            const vol = parseInt(ctrl.value ?? '70', 10);
            if (!isNaN(vol)) setVolume(Math.min(100, Math.max(0, vol)));
            break;
          }
        }
      },
      onError: (msg) => {
        if (!hasReceivedMessage.current) {
          setError(msg);
        } else {
          setError(msg);
        }
      },
    });
    ws.onopen = () => {
      triggerSync();
    };

    wsRef.current = ws;

    return () => {
      if (wsRef.current) wsRef.current.close(1000, 'Screen unmounted');
      voiceService.stopSpeaking();
    };
  }, [serverUrl, tenantId, sessionKey, mode, appendToken, finalizeMessage, router, setError, triggerSync]);

  useEffect(() => {
    if (messages.length > 0) {
      setTimeout(() => {
        flatListRef.current?.scrollToEnd({ animated: true });
      }, 100);
    }
  }, [messages.length, messages]);

  const handleSendMessage = async (customText?: string) => {
    const textToSend = customText || inputText.trim() || (pendingImages.length > 0 ? 'Analizá esta imagen.' : '');
    if (!textToSend || isStreaming) return;
    
    const imagesToSend = !customText && pendingImages.length > 0
      ? pendingImages.map(({ mime_type, data_base64 }) => ({ mime_type, data_base64 }))
      : undefined;
    if (!customText) {
      setInputText('');
      setPendingImages([]);
    }
    clearError();
    
    if (mode === 'cloud') {
      const newUserMsg = {
        id: nanoid(),
        role: 'user' as const,
        content: textToSend,
        timestamp: Date.now(),
        isStreaming: false
      };
      
      const updatedMessagesForApi = [...messages, newUserMsg];

      addUserMessage(textToSend);
      startAssistantMessage();

      try {
        await cloudRouter.streamCloud(selectedProviderId, selectedModel, updatedMessagesForApi, {
          onToken: appendToken,
          onDone: () => {
            finalizeMessage();
            const currentMsgs = useChatStore.getState().messages;
            const lastMsg = currentMsgs[currentMsgs.length - 1];
            
            if (isConversationMode && lastMsg && lastMsg.role === 'assistant') {
              voiceService.speak(lastMsg.content, language === 'es' ? 'es-ES' : 'en-US', () => {
                if (useChatStore.getState().isConversationMode) {
                  toggleVoice();
                }
              });
            }
          },
          onError: setError,
        });
      } catch (e: any) {
        setError(e.message || 'Cloud stream failed');
      }
    } else {
      const clientMsgId = nanoid();
      const wsOpen = wsRef.current && wsRef.current.readyState === WebSocket.OPEN;
      if (!isOnline || !wsOpen) {
        addUserMessage(textToSend, { clientMsgId, syncStatus: 'pending' });
        await enqueueOfflineChatMessage({
          client_msg_id: clientMsgId,
          prompt: textToSend,
          task_type: 'chat',
          images: imagesToSend,
        });
        return;
      }

      addUserMessage(textToSend, { clientMsgId, syncStatus: 'synced' });
      startAssistantMessage();
      try {
        bffClient.sendChatMessage(wsRef.current!, textToSend, 'chat', imagesToSend, clientMsgId);
      } catch {
        markMessageSyncStatus(clientMsgId, 'pending');
        await enqueueOfflineChatMessage({
          client_msg_id: clientMsgId,
          prompt: textToSend,
          task_type: 'chat',
          images: imagesToSend,
        });
      }
    }
  };

  const toggleVoice = async () => {
    if (isListening) return;
    if (!serverUrl || !tenantId || !sessionKey) {
      setError('Conectate al servidor Aegis en Modo Satélite para usar reconocimiento de voz.');
      return;
    }

    const granted = await voiceService.requestPermissions();
    if (!granted) {
      setError('Se requiere permiso de micrófono');
      return;
    }

    setIsListening(true);
    clearError();
    try {
      const outcome = await voiceService.processInteractiveVoiceTurn(
        serverUrl,
        tenantId,
        sessionKey,
        {
          hangoverMs: 2400,
          mode: isConversationMode ? 'followup' : 'direct',
          lang: language === 'es' ? 'es-AR' : 'en-US',
          userGender,
          personaTone,
        },
      );
      if (outcome.kind === 'rejected') {
        setError('Voz no reconocida por el filtro biométrico.');
        return;
      }
      if (outcome.kind === 'wake_farewell') {
        if (isConversationMode) {
          setConversationMode(false);
        }
        return;
      }
      if (outcome.kind === 'command' && outcome.command) {
        await handleSendMessage(outcome.command);
      }
    } catch (e: any) {
      setError(e?.message || 'Error procesando audio');
    } finally {
      setIsListening(false);
    }
  };

  // Trigger hands-free voice capture or dispatch pending foreground wake command
  useEffect(() => {
    if (mode !== 'cloud' && serverUrl && tenantId && sessionKey) {
      consumePendingVoiceCommand()
        .then((cmd) => {
          if (cmd && cmd.trim()) {
            handleSendMessage(cmd.trim());
            return;
          }
          return consumeAssistLaunchTrigger().then((triggered) => {
            if (triggered) {
              toggleVoice();
            }
          });
        })
        .catch(() => {});
    }
  }, [mode, serverUrl, tenantId, sessionKey]);

  const toggleConversationMode = () => {
    const newMode = !isConversationMode;
    setConversationMode(newMode);
    if (newMode) {
      Alert.alert(t.hands_free_on, t.hands_free_desc);
      if (!isListening) toggleVoice();
    } else {
      voiceService.stopSpeaking();
    }
  };

  const handlePickDocument = async () => {
    try {
      const result = await DocumentPicker.getDocumentAsync({
        type: '*/*',
        copyToCacheDirectory: true,
      });

      if (result.canceled) return;

      setIsUploading(true);
      const asset = result.assets[0];
      if (asset.mimeType?.startsWith('image/') && mode !== 'cloud') {
        if (pendingImages.length >= 4) {
          Alert.alert('Límite', 'Podés adjuntar hasta 4 imágenes por mensaje.');
          return;
        }
        const b64 = await FileSystem.readAsStringAsync(asset.uri, {
          encoding: FileSystem.EncodingType.Base64,
        });
        setPendingImages((prev) => [
          ...prev,
          { mime_type: asset.mimeType || 'image/jpeg', data_base64: b64, name: asset.name },
        ]);
        return;
      }
      
      const formData = new FormData();
      formData.append('tenant_id', tenantId!);
      formData.append('session_key', sessionKey!);
      // @ts-ignore - FormData expects specific fields in React Native
      formData.append('file', {
        uri: asset.uri,
        name: asset.name,
        type: asset.mimeType || 'application/octet-stream',
      });

      const res = await bffClient.uploadFile(serverUrl!, formData);
      if (res.status === 'success') {
        Alert.alert('Success', 'File injected to workspace');
      } else {
        setError(res.message || 'Upload failed');
      }
    } catch (e: any) {
      setError(e.message || 'File picker error');
    } finally {
      setIsUploading(false);
    }
  };

  const renderMessage = ({ item }: { item: ChatMessage }) => (
    <ChatBubble message={item} language={language} />
  );

  return (
    <SafeAreaView style={styles.container}>
      <StatusBar barStyle="light-content" />
      
      <View style={styles.header}>
        <View>
          <Text style={styles.headerTitle}>{t.terminal_title}</Text>
          <TouchableOpacity onPress={() => setShowModeSelector(true)}>
            <Text style={styles.headerStatus}>
              ● {mode.toUpperCase()} · {selectedProviderId} ({selectedModel})
            </Text>
            {mode !== 'cloud' && (
              <View style={styles.sirenBadge}>
                <Ionicons name="volume-medium" size={10} color="#00E5CC" />
                <Text style={styles.sirenBadgeText}>{sirenEngine || 'Siren Standby'}</Text>
              </View>
            )}
          </TouchableOpacity>
        </View>
        <View style={styles.headerActions}>
          <TouchableOpacity
            onPress={() => router.push('/(main)/proactive-cards')}
            style={styles.settingsButton}
          >
            <Ionicons name="notifications-outline" size={19} color={pendingCardCount > 0 ? '#00E5CC' : '#7C6FE0'} />
            {pendingCardCount > 0 && (
              <View style={styles.cardBadge}>
                <Text style={styles.cardBadgeText}>{pendingCardCount > 9 ? '9+' : pendingCardCount}</Text>
              </View>
            )}
          </TouchableOpacity>
          <TouchableOpacity 
            onPress={toggleConversationMode} 
            style={[styles.settingsButton, isConversationMode && styles.activeHandsFree]}
          >
            <Ionicons name={isConversationMode ? "infinite" : "mic-circle-outline"} size={20} color={isConversationMode ? "#00E5CC" : "#7C6FE0"} />
          </TouchableOpacity>
          <TouchableOpacity onPress={() => router.push('/(main)/settings')} style={styles.settingsButton}>
            <Ionicons name="settings-outline" size={18} color="#7C6FE0" />
          </TouchableOpacity>
          <TouchableOpacity onPress={() => logout()} style={styles.logoutButton}>
            <Text style={styles.logoutText}>EXIT</Text>
          </TouchableOpacity>
        </View>
      </View>

      {(!isOnline || isSyncing || pendingCount > 0) && (
        <TouchableOpacity onPress={triggerSync} style={styles.syncBanner}>
          <Text style={styles.syncBannerText}>
            {!isOnline
              ? `Sin conexión · ${pendingCount} pendiente${pendingCount === 1 ? '' : 's'} en cola offline`
              : isSyncing
                ? 'Sincronizando cola offline...'
                : `${pendingCount} pendiente${pendingCount === 1 ? '' : 's'} · Tocar para sincronizar`}
          </Text>
        </TouchableOpacity>
      )}

      {isProcessingTool && (
        <View style={styles.toolBanner}>
          <ActivityIndicator size="small" color="#7C6FE0" style={{ marginRight: 10 }} />
          <Text style={styles.toolText}>{t.bridge_accessing}</Text>
        </View>
      )}

      <TypedFlatList
        ref={flatListRef}
        data={messages}
        renderItem={renderMessage}
        keyExtractor={(item: ChatMessage) => item.id}
        contentContainerStyle={styles.listContent}
        ListEmptyComponent={
          <View style={styles.emptyContainer}>
            <Text style={styles.emptyText}>{t.status_secure}</Text>
            <View style={styles.emptyActions}>
              <TouchableOpacity 
                style={[styles.miniOauthBtn, { borderColor: '#4285F433' }]} 
                onPress={() => router.push('/(main)/connected-accounts')}
              >
                <MaterialCommunityIcons name="google" size={14} color="#4285F4" />
                <Text style={styles.miniOauthText}>{t.link_services} Google</Text>
              </TouchableOpacity>
              <TouchableOpacity 
                style={[styles.miniOauthBtn, { borderColor: '#1DB95433' }]} 
                onPress={() => router.push('/(main)/connected-accounts')}
              >
                <MaterialCommunityIcons name="spotify" size={14} color="#1DB954" />
                <Text style={styles.miniOauthText}>{t.link_services} Spotify</Text>
              </TouchableOpacity>
            </View>
          </View>
        }
      />

      {error && (
        <View style={styles.errorBanner}>
          <Text style={styles.errorText}>{error}</Text>
        </View>
      )}

      <MusicPlayer />

      <KeyboardAvoidingView behavior={Platform.OS === 'ios' ? 'padding' : 'height'} keyboardVerticalOffset={Platform.OS === 'ios' ? 0 : 20}>
        {pendingImages.length > 0 && (
          <View style={styles.imageStrip}>
            {pendingImages.map((img, idx) => (
              <TouchableOpacity
                key={`img-${idx}`}
                style={styles.imageChip}
                onPress={() => setPendingImages((prev) => prev.filter((_, i) => i !== idx))}
              >
                <Ionicons name="image-outline" size={14} color="#00E5CC" />
                <Text style={styles.imageChipText} numberOfLines={1}>
                  {img.name || `Imagen ${idx + 1}`} ×
                </Text>
              </TouchableOpacity>
            ))}
          </View>
        )}
        <View style={styles.inputContainer}>
          <TouchableOpacity style={styles.actionButton} onPress={handlePickDocument} disabled={isUploading}>
            {isUploading ? <ActivityIndicator size="small" color="#00E5CC" /> : <Ionicons name="add-circle-outline" size={24} color="#00E5CC" />}
          </TouchableOpacity>

          <VoiceButton isListening={isListening} onPress={toggleVoice} />
          
          <TextInput
            style={styles.input}
            value={inputText}
            onChangeText={setInputText}
            placeholder={isListening ? t.listening : t.input_placeholder}
            placeholderTextColor="#666"
            multiline
            editable={!isStreaming}
          />
          
          <TouchableOpacity
            style={[styles.sendButton, ((!inputText.trim() && pendingImages.length === 0) || isStreaming) && styles.sendButtonDisabled]}
            onPress={() => handleSendMessage()}
            disabled={(!inputText.trim() && pendingImages.length === 0) || isStreaming}
          >
            {isStreaming ? <ActivityIndicator size="small" color="#000" /> : <Ionicons name="send" size={18} color="#000" />}
          </TouchableOpacity>
        </View>
      </KeyboardAvoidingView>
      <ModeSelector visible={showModeSelector} onClose={() => setShowModeSelector(false)} />
    </SafeAreaView>
  );
}

const styles = StyleSheet.create({
  container: { flex: 1, backgroundColor: '#050505' },
  header: { flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center', padding: 16, borderBottomWidth: 1, borderBottomColor: '#1A1A1A' },
  headerTitle: { color: '#00E5CC', fontSize: 14, fontWeight: '900', letterSpacing: 2 },
  headerStatus: { color: '#666', fontSize: 10, marginTop: 2 },
  sirenBadge: { flexDirection: 'row', alignItems: 'center', backgroundColor: 'rgba(0, 229, 204, 0.05)', paddingHorizontal: 6, paddingVertical: 2, borderRadius: 4, marginTop: 4, alignSelf: 'flex-start', borderWidth: 0.5, borderColor: 'rgba(0, 229, 204, 0.2)' },
  sirenBadgeText: { color: '#00E5CC', fontSize: 8, fontWeight: 'bold', marginLeft: 4, textTransform: 'uppercase' },
  headerActions: { flexDirection: 'row', alignItems: 'center' },
  settingsButton: { padding: 8, marginRight: 8 },
  activeHandsFree: { backgroundColor: 'rgba(0, 229, 204, 0.1)', borderRadius: 20 },
  logoutButton: { padding: 8 },
  logoutText: { color: '#7C6FE0', fontSize: 12, fontWeight: 'bold' },
  toolBanner: { flexDirection: 'row', backgroundColor: '#0F0D1A', padding: 10, alignItems: 'center', justifyContent: 'center', borderBottomWidth: 1, borderBottomColor: '#7C6FE033' },
  toolText: { color: '#7C6FE0', fontSize: 10, fontWeight: 'bold', letterSpacing: 1 },
  listContent: { padding: 16, paddingBottom: 32 },
  emptyContainer: { flex: 1, alignItems: 'center', justifyContent: 'center', marginTop: 100 },
  emptyText: { color: '#1A1A1A', fontSize: 12, fontWeight: 'bold', letterSpacing: 3 },
  errorBanner: { backgroundColor: 'rgba(255, 0, 0, 0.1)', padding: 8, alignItems: 'center' },
  errorText: { color: '#FF4444', fontSize: 12 },
  inputContainer: { flexDirection: 'row', padding: 10, backgroundColor: '#0A0A0A', borderTopWidth: 1, borderTopColor: '#1A1A1A', alignItems: 'center' },
  imageStrip: { flexDirection: 'row', flexWrap: 'wrap', gap: 6, paddingHorizontal: 12, paddingVertical: 6, backgroundColor: '#0A0A0A', borderTopWidth: 1, borderTopColor: '#1A1A1A' },
  imageChip: { flexDirection: 'row', alignItems: 'center', gap: 4, backgroundColor: 'rgba(0, 229, 204, 0.12)', borderColor: 'rgba(0, 229, 204, 0.35)', borderWidth: 1, borderRadius: 12, paddingHorizontal: 8, paddingVertical: 4, maxWidth: 160 },
  imageChipText: { color: '#00E5CC', fontSize: 11 },
  actionButton: { padding: 8, position: 'relative' },
  input: { flex: 1, backgroundColor: '#111', borderRadius: 20, paddingHorizontal: 16, paddingVertical: 8, marginRight: 8, color: '#FFF', fontSize: 15, maxHeight: 100 },
  sendButton: { backgroundColor: '#00E5CC', width: 40, height: 40, borderRadius: 20, justifyContent: 'center', alignItems: 'center' },
  sendButtonDisabled: { backgroundColor: '#1A1A1A' },
  emptyActions: { flexDirection: 'row', gap: 12, marginTop: 24 },
  miniOauthBtn: { flexDirection: 'row', alignItems: 'center', gap: 6, paddingHorizontal: 12, paddingVertical: 8, borderRadius: 20, borderWidth: 1, backgroundColor: 'rgba(255,255,255,0.03)' },
  miniOauthText: { color: 'rgba(255,255,255,0.4)', fontSize: 10, fontWeight: 'bold' },
  syncBanner: { backgroundColor: 'rgba(245, 158, 11, 0.14)', paddingVertical: 6, paddingHorizontal: 12, borderBottomWidth: 1, borderBottomColor: 'rgba(245, 158, 11, 0.3)' },
  syncBannerText: { color: '#FCD34D', fontSize: 11, textAlign: 'center', fontWeight: '600' },
  cardBadge: { position: 'absolute', top: 2, right: 2, backgroundColor: '#10B981', borderRadius: 8, minWidth: 14, height: 14, alignItems: 'center', justifyContent: 'center', paddingHorizontal: 3 },
  cardBadgeText: { color: '#000', fontSize: 8, fontWeight: '900' },
});
