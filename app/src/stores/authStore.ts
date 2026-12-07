import { create } from 'zustand';
import type { AppMode } from '@/types/auth';
import * as secureStorage from '@/services/secureStorage';
import type { ServerProfile } from '@/services/secureStorage';
import { isPrivateLanHost } from '@/services/urlPolicy';
import { revokeMobilePushToken } from '@/services/proactiveService';

interface AuthState {
  // Runtime state
  isAuthenticated: boolean;
  sessionKey: string | null;
  tenantId: string | null;
  serverUrl: string | null;
  remoteServerUrl: string | null;
  localServerUrl: string | null;
  serverProfile: ServerProfile;
  mode: AppMode;

  // Actions
  initFromStorage: () => Promise<void>;
  loginSuccess: (params: {
    sessionKey: string;
    tenantId: string;
    serverUrl: string;
    remoteServerUrl?: string | null;
    localServerUrl?: string | null;
  }) => Promise<void>;
  setDualEndpoints: (remoteUrl: string | null, localUrl: string | null) => Promise<void>;
  switchServerProfile: (profile: ServerProfile) => Promise<boolean>;
  setMode: (mode: AppMode) => Promise<void>;
  logout: () => Promise<void>;
}

function isLanUrl(raw: string): boolean {
  try {
    return isPrivateLanHost(new URL(raw).hostname);
  } catch {
    return false;
  }
}

export const useAuthStore = create<AuthState>((set, get) => ({
  isAuthenticated: false,
  sessionKey: null,
  tenantId: null,
  serverUrl: null,
  remoteServerUrl: null,
  localServerUrl: null,
  serverProfile: 'remote',
  mode: 'satellite',

  initFromStorage: async () => {
    const [sessionKey, tenantId, serverUrl, remoteUrl, localUrl, serverProfile, mode] =
      await Promise.all([
        secureStorage.getSessionKey(),
        secureStorage.getTenantId(),
        secureStorage.getServerUrl(),
        secureStorage.getRemoteServerUrl(),
        secureStorage.getLocalServerUrl(),
        secureStorage.getServerProfile(),
        secureStorage.getActiveMode(),
      ]);

    const activeMode = (mode as AppMode) || 'satellite';

    set({
      isAuthenticated: !!sessionKey || activeMode === 'cloud',
      sessionKey,
      tenantId,
      serverUrl,
      remoteServerUrl: remoteUrl,
      localServerUrl: localUrl,
      serverProfile,
      mode: activeMode,
    });
  },

  loginSuccess: async ({ sessionKey, tenantId, serverUrl, remoteServerUrl, localServerUrl }) => {
    const lan = isLanUrl(serverUrl);
    const nextProfile: ServerProfile = lan ? 'lan' : 'remote';
    const nextRemote = remoteServerUrl !== undefined ? remoteServerUrl : lan ? get().remoteServerUrl : serverUrl;
    const nextLocal = localServerUrl !== undefined ? localServerUrl : lan ? serverUrl : get().localServerUrl;

    await Promise.all([
      secureStorage.saveSessionKey(sessionKey),
      secureStorage.saveTenantId(tenantId),
      secureStorage.saveServerUrl(serverUrl),
      secureStorage.saveRemoteServerUrl(nextRemote ?? null),
      secureStorage.saveLocalServerUrl(nextLocal ?? null),
      secureStorage.saveServerProfile(nextProfile),
      secureStorage.saveActiveMode('satellite'),
    ]);
    set({
      isAuthenticated: true,
      sessionKey,
      tenantId,
      serverUrl,
      remoteServerUrl: nextRemote ?? null,
      localServerUrl: nextLocal ?? null,
      serverProfile: nextProfile,
      mode: 'satellite',
    });
  },

  setDualEndpoints: async (remoteUrl, localUrl) => {
    await Promise.all([
      secureStorage.saveRemoteServerUrl(remoteUrl),
      secureStorage.saveLocalServerUrl(localUrl),
    ]);
    set({ remoteServerUrl: remoteUrl, localServerUrl: localUrl });
  },

  switchServerProfile: async (profile) => {
    const { remoteServerUrl, localServerUrl } = get();
    const target = profile === 'remote' ? remoteServerUrl : localServerUrl;
    if (!target) return false;
    await Promise.all([
      secureStorage.saveServerUrl(target),
      secureStorage.saveServerProfile(profile),
    ]);
    set({ serverUrl: target, serverProfile: profile });
    return true;
  },

  setMode: async (mode) => {
    await secureStorage.saveActiveMode(mode);
    const sessionKey = await secureStorage.getSessionKey();
    set({
      mode,
      isAuthenticated: mode === 'cloud' || !!sessionKey,
    });
  },

  logout: async () => {
    const { serverUrl, tenantId, sessionKey } = get();
    if (serverUrl && tenantId && sessionKey) {
      const deviceId = await secureStorage.getOrCreateMobileDeviceId().catch(() => null);
      if (deviceId) {
        await revokeMobilePushToken(serverUrl, tenantId, sessionKey, deviceId);
      }
    }
    await secureStorage.clearSession();
    set({
      isAuthenticated: false,
      sessionKey: null,
      tenantId: null,
      mode: 'satellite',
    });
  },
}));
