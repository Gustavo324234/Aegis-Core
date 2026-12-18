import { create } from 'zustand';
import * as secureStorage from '@/services/secureStorage';
import { PROVIDERS } from '@/constants/providers';
import { Language } from '@/constants/i18n';
import { fetchPersona } from '@/services/bffClient';
import { detectPersonaTone, PersonaTone, UserGender } from '@/audio/wakePhrases';
import { useAuthStore } from './authStore';

interface SettingsState {
  selectedProviderId: string;
  selectedModel: string;
  language: Language;
  userGender: UserGender;
  personaTone: PersonaTone;
  apiKeys: Record<string, boolean>;
  agentPersona: string;
  isPersonaConfigured: boolean;
  
  loadSettings: () => Promise<void>;
  setProvider: (providerId: string) => Promise<void>;
  setModel: (model: string) => Promise<void>;
  setLanguage: (lang: Language) => Promise<void>;
  setUserGender: (gender: UserGender) => Promise<void>;
  refreshApiKeys: () => Promise<void>;
  fetchAgentPersona: () => Promise<void>;
}

export const useSettingsStore = create<SettingsState>((set, get) => ({
  selectedProviderId: 'openai',
  selectedModel: 'gpt-4o-mini',
  language: 'es',
  userGender: 'neutral',
  personaTone: 'cordial',
  apiKeys: {},
  agentPersona: '',
  isPersonaConfigured: false,

  loadSettings: async () => {
    const providerId = await secureStorage.getActiveProvider() || 'openai';
    const provider = PROVIDERS.find((p) => p.id === providerId) || PROVIDERS[0];
    const model = await secureStorage.getSelectedModel(provider.id, provider.defaultModel);
    const lang = await secureStorage.getItem('app_lang') as Language || 'es';
    const storedGender = await secureStorage.getItem('voice_user_gender');
    const userGender: UserGender =
      storedGender === 'male' || storedGender === 'female' ? storedGender : 'neutral';
    const storedTone = await secureStorage.getItem('voice_persona_tone');
    const personaTone: PersonaTone =
      storedTone === 'warm' || storedTone === 'direct' ? storedTone : 'cordial';

    await get().refreshApiKeys();
    set({
      selectedProviderId: provider.id,
      selectedModel: model,
      language: lang,
      userGender,
      personaTone,
    });
  },

  setProvider: async (providerId) => {
    const provider = PROVIDERS.find((p) => p.id === providerId) || PROVIDERS[0];
    await secureStorage.saveActiveProvider(providerId);
    const model = await secureStorage.getSelectedModel(providerId, provider.defaultModel);
    set({ selectedProviderId: providerId, selectedModel: model });
  },

  setModel: async (model) => {
    const { selectedProviderId } = get();
    await secureStorage.saveSelectedModel(selectedProviderId, model);
    set({ selectedModel: model });
  },

  setLanguage: async (lang) => {
    await secureStorage.setItem('app_lang', lang);
    set({ language: lang });
  },

  setUserGender: async (userGender) => {
    await secureStorage.setItem('voice_user_gender', userGender);
    set({ userGender });
  },

  refreshApiKeys: async () => {
    const keys: Record<string, boolean> = {};
    for (const p of PROVIDERS) {
      const key = await secureStorage.getApiKey(p.id);
      keys[p.id] = !!key;
    }
    set({ apiKeys: keys });
  },

  fetchAgentPersona: async () => {
    const { serverUrl, tenantId, sessionKey } = useAuthStore.getState();
    if (!serverUrl || !tenantId || !sessionKey) return;
    try {
      const result = await fetchPersona(serverUrl, tenantId, sessionKey);
      const tone = result.persona ? detectPersonaTone(result.persona) : get().personaTone;
      await secureStorage.setItem('voice_persona_tone', tone).catch(() => {});
      set({
        agentPersona: result.persona,
        isPersonaConfigured: result.is_configured,
        personaTone: tone,
      });
    } catch {
      // best-effort
    }
  }
}));
