import * as Notifications from 'expo-notifications';
import { DeviceEventEmitter, NativeModules, Platform } from 'react-native';
import * as secureStorage from '@/services/secureStorage';
import { isOtpOrSensitive2FA, shouldForwardNotification } from './notificationFilter';

export { isOtpOrSensitive2FA, shouldForwardNotification };

export interface AegisNotification {
  id: string;
  app: string;
  title: string;
  message: string;
  timestamp: number;
}

export interface MobileNotificationPayload {
  package_name: string;
  app_label: string;
  title: string;
  body: string;
  posted_at_ms: number;
  dedup_key: string;
}

export interface NotificationAuthContext {
  serverUrl: string | null;
  tenantId: string | null;
  sessionKey: string | null;
}

const ALLOWED_PACKAGES_KEY = 'allowedNotificationPackages';
let notificationHistory: AegisNotification[] = [];
const MAX_HISTORY = 20;

export async function getAllowedNotificationPackages(): Promise<string[]> {
  try {
    const raw = await secureStorage.getItem(ALLOWED_PACKAGES_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed)
      ? parsed.filter((x): x is string => typeof x === 'string' && x.trim().length > 0)
      : [];
  } catch {
    return [];
  }
}

export async function setAllowedNotificationPackages(packages: string[]): Promise<void> {
  const clean = Array.from(new Set(packages.map((p) => p.trim()).filter(Boolean)));
  await secureStorage.setItem(ALLOWED_PACKAGES_KEY, JSON.stringify(clean));
}

export async function forwardNotificationIfAllowed(
  payload: MobileNotificationPayload,
  auth: NotificationAuthContext,
  allowlistOverride?: string[],
): Promise<boolean> {
  const allowlist = allowlistOverride ?? (await getAllowedNotificationPackages());
  if (!shouldForwardNotification(payload, allowlist)) {
    return false;
  }
  if (!auth.serverUrl || !auth.tenantId || !auth.sessionKey) {
    return false;
  }
  const res = await fetch(`${auth.serverUrl}/api/personal/mobile-notifications`, {
    method: 'POST',
    headers: {
      'Content-Type': 'application/json',
      'x-citadel-tenant': auth.tenantId,
      'x-citadel-key': auth.sessionKey,
    },
    body: JSON.stringify(payload),
  });
  return res.ok;
}

export function setupNotificationListener(getAuth?: () => NotificationAuthContext) {
  void Notifications.setNotificationCategoryAsync('PROACTIVE_PROPOSAL', [
    {
      identifier: 'APPROVE_ACTION',
      buttonTitle: 'Aprobar',
      options: { opensAppToForeground: false },
    },
    {
      identifier: 'DISMISS_ACTION',
      buttonTitle: 'Descartar',
      options: { opensAppToForeground: false, isDestructive: true },
    },
  ]).catch(() => {});

  Notifications.addNotificationResponseReceivedListener((response) => {
    const actionId = response.actionIdentifier;
    const proposalId = response.notification.request.content.data?.proposalId as number | undefined;
    if (!proposalId || !getAuth) return;
    const auth = getAuth();
    if (!auth.serverUrl || !auth.tenantId || !auth.sessionKey) return;

    const endpoint =
      actionId === 'APPROVE_ACTION'
        ? 'approve'
        : actionId === 'DISMISS_ACTION'
          ? 'dismiss'
          : null;
    if (!endpoint) return;

    void fetch(`${auth.serverUrl}/api/personal/proactive/${proposalId}/${endpoint}`, {
      method: 'POST',
      headers: {
        'x-citadel-tenant': auth.tenantId,
        'x-citadel-key': auth.sessionKey,
      },
    }).catch(() => {});
  });

  if (Platform.OS === 'android') {
    DeviceEventEmitter.addListener(
      'AegisNotificationCaptured',
      (payload: MobileNotificationPayload) => {
        if (getAuth) {
          void forwardNotificationIfAllowed(payload, getAuth()).catch(() => {});
        }
      },
    );
  }

  Notifications.addNotificationReceivedListener((notification) => {
    const { title, body, data } = notification.request.content;
    const appName = (data?.appName as string) || 'System';

    const newNote: AegisNotification = {
      id: notification.request.identifier,
      app: appName,
      title: title || 'Unknown',
      message: body || '',
      timestamp: Date.now(),
    };

    notificationHistory = [newNote, ...notificationHistory].slice(0, MAX_HISTORY);
  });
}

export async function getRecentNotifications(limit: number = 5): Promise<AegisNotification[]> {
  return notificationHistory.slice(0, limit);
}

export async function clearNotifications() {
  notificationHistory = [];
}

export async function openAndroidNotificationListenerSettings(): Promise<boolean> {
  if (Platform.OS === 'android' && NativeModules.AegisAssistantModule?.openNotificationListenerSettings) {
    return Boolean(await NativeModules.AegisAssistantModule.openNotificationListenerSettings());
  }
  return false;
}

export async function requestNotificationAccess() {
  if (Platform.OS === 'android') {
    await openAndroidNotificationListenerSettings();
  }
  const { status } = await Notifications.requestPermissionsAsync();
  return status === 'granted';
}
