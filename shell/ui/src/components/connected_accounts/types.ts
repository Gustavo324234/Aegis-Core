export interface OAuthProviderStatus {
  connected: boolean;
  scope?: string | null;
  email?: string | null;
  client_configured?: boolean;
  client_id?: string | null;
  has_client_secret?: boolean;
  redirect_uri?: string | null;
}

export interface WhatsAppRateConfig {
  min_interval_secs: number;
  max_per_minute: number;
  max_per_hour: number;
  max_per_day: number;
  max_per_recipient_10m: number;
  dedup_window_secs: number;
}

export interface WhatsAppRateUsage {
  sent_last_minute: number;
  sent_last_hour: number;
  sent_last_day: number;
  config: WhatsAppRateConfig;
}

export interface WhatsAppPendingMessage {
  id: string;
  to_input: string;
  to_jid: string;
  recipient_label: string;
  text: string;
  created_at_epoch: number;
  expires_at_epoch: number;
}

export interface WhatsAppConnectionState {
  tenant_id?: string;
  status: 'disconnected' | 'connecting' | 'qr_ready' | 'connected' | 'logged_out' | string;
  connected: boolean;
  phone?: string | null;
  name?: string | null;
  jid?: string | null;
  qr_data_url?: string | null;
  qr_updated_at?: string | null;
  last_error?: string | null;
  chats_count?: number;
}

export interface WhatsAppStatusResponse {
  bridge_available: boolean;
  has_saved_session: boolean;
  require_confirmation: boolean;
  rate_usage: WhatsAppRateUsage;
  pending_messages: WhatsAppPendingMessage[];
  connection: WhatsAppConnectionState;
}

export function getApiBase(): string {
  if (typeof window === 'undefined') return '';
  const match = window.location.pathname.match(/^\/u\/[^/]+/);
  return match ? match[0] : '';
}

export function formatEpochTime(epochSecs: number): string {
  if (!epochSecs) return '';
  try {
    return new Date(epochSecs * 1000).toLocaleTimeString([], {
      hour: '2-digit',
      minute: '2-digit',
    });
  } catch {
    return '';
  }
}
