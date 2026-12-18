import React from 'react';
import { View, Text, TouchableOpacity, StyleSheet } from 'react-native';
import { Ionicons } from '@expo/vector-icons';
import * as voiceService from '@/services/voiceService';
import type { SyncDeliveryStatus } from '@/types/chat';

interface ChatBubbleProps {
  message: {
    role: 'user' | 'assistant';
    content: string;
    isStreaming: boolean;
    timestamp: number;
    proactiveProposalId?: number;
    syncStatus?: SyncDeliveryStatus;
  };
  language: 'en' | 'es';
  onApproveProposal?: (id: number) => void;
  onDismissProposal?: (id: number) => void;
}

export default function ChatBubble({
  message,
  language,
  onApproveProposal,
  onDismissProposal,
}: ChatBubbleProps) {
  const isUser = message.role === 'user';
  const syncLabel =
    message.syncStatus === 'pending'
      ? language === 'es'
        ? '· Pendiente'
        : '· Pending'
      : message.syncStatus === 'syncing'
        ? language === 'es'
          ? '· Sincronizando'
          : '· Syncing'
        : message.syncStatus === 'failed'
          ? language === 'es'
            ? '· Reintentar al conectar'
            : '· Retry on reconnect'
          : '';

  return (
    <View style={[styles.bubble, isUser ? styles.userBubble : styles.assistantBubble]}>
      <View style={styles.header}>
        <Text style={[styles.roleText, isUser ? styles.userRole : styles.assistantRole]}>
          {isUser ? 'USER' : 'AEGIS'}
        </Text>
        {!isUser && !message.isStreaming && (
          <TouchableOpacity
            onPress={() => voiceService.speak(message.content, language === 'es' ? 'es-ES' : 'en-US')}
          >
            <Ionicons name="volume-medium-outline" size={16} color="#7C6FE0" />
          </TouchableOpacity>
        )}
      </View>
      <Text style={[styles.messageText, isUser ? styles.userText : styles.assistantText]}>
        {message.content}
        {message.isStreaming && <Text style={styles.cursor}> ▍</Text>}
      </Text>
      {typeof message.proactiveProposalId === 'number' && !message.isStreaming && (
        <View style={styles.actionRow}>
          <TouchableOpacity
            onPress={() => onApproveProposal?.(message.proactiveProposalId!)}
            style={styles.approveBtn}
          >
            <Text style={styles.approveText}>{language === 'es' ? 'Aprobar' : 'Approve'}</Text>
          </TouchableOpacity>
          <TouchableOpacity
            onPress={() => onDismissProposal?.(message.proactiveProposalId!)}
            style={styles.dismissBtn}
          >
            <Text style={styles.dismissText}>{language === 'es' ? 'Descartar' : 'Dismiss'}</Text>
          </TouchableOpacity>
        </View>
      )}
      <Text style={styles.timestamp}>
        {new Date(message.timestamp).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}
        {syncLabel ? ` ${syncLabel}` : ''}
      </Text>
    </View>
  );
}

const styles = StyleSheet.create({
  bubble: { maxWidth: '85%', padding: 12, borderRadius: 12, marginBottom: 16 },
  header: { flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center', marginBottom: 4 },
  roleText: { fontSize: 9, fontWeight: 'bold', letterSpacing: 1 },
  userRole: { color: '#666' },
  assistantRole: { color: '#7C6FE0' },
  userBubble: { alignSelf: 'flex-end', backgroundColor: '#1A1A1A', borderBottomRightRadius: 2 },
  assistantBubble: {
    alignSelf: 'flex-start',
    backgroundColor: '#0A0A0A',
    borderWidth: 1,
    borderColor: '#1A1A1A',
    borderBottomLeftRadius: 2,
  },
  messageText: { fontSize: 15, lineHeight: 22 },
  userText: { color: '#FFF' },
  assistantText: { color: '#EEE' },
  cursor: { color: '#00E5CC', fontWeight: 'bold' },
  actionRow: { flexDirection: 'row', gap: 8, marginTop: 10 },
  approveBtn: {
    backgroundColor: 'rgba(16,185,129,0.2)',
    borderWidth: 1,
    borderColor: 'rgba(16,185,129,0.45)',
    paddingHorizontal: 12,
    paddingVertical: 6,
    borderRadius: 8,
  },
  approveText: { color: '#6EE7B7', fontSize: 12, fontWeight: '600' },
  dismissBtn: {
    backgroundColor: 'rgba(255,255,255,0.06)',
    borderWidth: 1,
    borderColor: 'rgba(255,255,255,0.15)',
    paddingHorizontal: 12,
    paddingVertical: 6,
    borderRadius: 8,
  },
  dismissText: { color: '#AAA', fontSize: 12 },
  timestamp: { fontSize: 9, color: '#666', marginTop: 6, textAlign: 'right' },
});
