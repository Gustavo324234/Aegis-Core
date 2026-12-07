import * as SecureStore from 'expo-secure-store';

export type ServerProfile = 'remote' | 'lan';

const KEYS = {
  SESSION: 'session_key',
  SERVER_URL: 'server_url',
  REMOTE_SERVER_URL: 'remote_server_url',
  LOCAL_SERVER_URL: 'local_server_url',
  SERVER_PROFILE: 'server_profile',
  TENANT_ID: 'tenant_id',
  MODE: 'active_mode',
  ACTIVE_PROVIDER: 'active_provider',
  API_KEY_PREFIX: 'api_key_',
  MODEL_PREFIX: 'model_',
  MOBILE_DEVICE_ID: 'mobile_device_id',
  LEGACY_CHAT_MEMORY: 'ank-chat-memory',
} as const;

export async function setItem(key: string, value: string): Promise<void> {
  await SecureStore.setItemAsync(key, value);
}

export async function getItem(key: string): Promise<string | null> {
  return SecureStore.getItemAsync(key);
}

export async function deleteItem(key: string): Promise<void> {
  await SecureStore.deleteItemAsync(key);
}

// Session — Satellite Mode
export async function saveSessionKey(key: string): Promise<void> {
  await SecureStore.setItemAsync(KEYS.SESSION, key);
}
export async function getSessionKey(): Promise<string | null> {
  return SecureStore.getItemAsync(KEYS.SESSION);
}
export async function clearSession(): Promise<void> {
  await SecureStore.deleteItemAsync(KEYS.SESSION);
}

// Server config — Satellite Mode (active + dual Remote/LAN profiles)
export async function saveServerUrl(url: string): Promise<void> {
  await SecureStore.setItemAsync(KEYS.SERVER_URL, url);
}
export async function getServerUrl(): Promise<string | null> {
  return SecureStore.getItemAsync(KEYS.SERVER_URL);
}

export async function saveRemoteServerUrl(url: string | null): Promise<void> {
  if (!url) {
    await SecureStore.deleteItemAsync(KEYS.REMOTE_SERVER_URL);
  } else {
    await SecureStore.setItemAsync(KEYS.REMOTE_SERVER_URL, url);
  }
}
export async function getRemoteServerUrl(): Promise<string | null> {
  return SecureStore.getItemAsync(KEYS.REMOTE_SERVER_URL);
}

export async function saveLocalServerUrl(url: string | null): Promise<void> {
  if (!url) {
    await SecureStore.deleteItemAsync(KEYS.LOCAL_SERVER_URL);
  } else {
    await SecureStore.setItemAsync(KEYS.LOCAL_SERVER_URL, url);
  }
}
export async function getLocalServerUrl(): Promise<string | null> {
  return SecureStore.getItemAsync(KEYS.LOCAL_SERVER_URL);
}

export async function saveServerProfile(profile: ServerProfile): Promise<void> {
  await SecureStore.setItemAsync(KEYS.SERVER_PROFILE, profile);
}
export async function getServerProfile(): Promise<ServerProfile> {
  const val = await SecureStore.getItemAsync(KEYS.SERVER_PROFILE);
  return val === 'lan' ? 'lan' : 'remote';
}

export async function saveTenantId(id: string): Promise<void> {
  await SecureStore.setItemAsync(KEYS.TENANT_ID, id);
}
export async function getTenantId(): Promise<string | null> {
  return SecureStore.getItemAsync(KEYS.TENANT_ID);
}

export async function getOrCreateMobileDeviceId(): Promise<string> {
  const existing = await SecureStore.getItemAsync(KEYS.MOBILE_DEVICE_ID);
  if (existing && existing.trim().length > 0) return existing;
  const generated = `android-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
  await SecureStore.setItemAsync(KEYS.MOBILE_DEVICE_ID, generated);
  return generated;
}

export async function getLegacyChatMemory(): Promise<string | null> {
  return SecureStore.getItemAsync(KEYS.LEGACY_CHAT_MEMORY);
}

export async function clearLegacyChatMemory(): Promise<void> {
  await SecureStore.deleteItemAsync(KEYS.LEGACY_CHAT_MEMORY);
}

// App mode
export async function saveActiveMode(mode: 'satellite' | 'cloud' | 'hybrid'): Promise<void> {
  await SecureStore.setItemAsync(KEYS.MODE, mode);
}
export async function getActiveMode(): Promise<'satellite' | 'cloud' | 'hybrid'> {
  const val = await SecureStore.getItemAsync(KEYS.MODE);
  if (val === 'cloud' || val === 'hybrid') return val as 'cloud' | 'hybrid';
  return 'satellite';
}

// Active Provider selection
export async function saveActiveProvider(providerId: string): Promise<void> {
  await SecureStore.setItemAsync(KEYS.ACTIVE_PROVIDER, providerId);
}
export async function getActiveProvider(): Promise<string | null> {
  return SecureStore.getItemAsync(KEYS.ACTIVE_PROVIDER);
}

// API keys — Cloud Mode
export async function saveApiKey(providerId: string, key: string): Promise<void> {
  await SecureStore.setItemAsync(`${KEYS.API_KEY_PREFIX}${providerId}`, key);
}
export async function getApiKey(providerId: string): Promise<string | null> {
  return SecureStore.getItemAsync(`${KEYS.API_KEY_PREFIX}${providerId}`);
}
export async function removeApiKey(providerId: string): Promise<void> {
  await SecureStore.deleteItemAsync(`${KEYS.API_KEY_PREFIX}${providerId}`);
}

// Model selection — Cloud Mode
export async function saveSelectedModel(providerId: string, model: string): Promise<void> {
  await SecureStore.setItemAsync(`${KEYS.MODEL_PREFIX}${providerId}`, model);
}
export async function getSelectedModel(providerId: string, defaultModel: string): Promise<string> {
  const saved = await SecureStore.getItemAsync(`${KEYS.MODEL_PREFIX}${providerId}`);
  return saved ?? defaultModel;
}

// Nuclear option
export async function clearAll(): Promise<void> {
  await Promise.all([
    SecureStore.deleteItemAsync(KEYS.SESSION),
    SecureStore.deleteItemAsync(KEYS.SERVER_URL),
    SecureStore.deleteItemAsync(KEYS.REMOTE_SERVER_URL),
    SecureStore.deleteItemAsync(KEYS.LOCAL_SERVER_URL),
    SecureStore.deleteItemAsync(KEYS.SERVER_PROFILE),
    SecureStore.deleteItemAsync(KEYS.TENANT_ID),
    SecureStore.deleteItemAsync(KEYS.MODE),
    SecureStore.deleteItemAsync(KEYS.ACTIVE_PROVIDER),
  ]);
}
