import type { HostId } from './hosts';

export type Provider = 'deepseek' | 'openrouter' | 'ollama' | 'compatible' | 'mcp' | HostId;
export type ApiKeyStorage = 'system' | 'plaintext_fallback' | 'legacy_plaintext';

export type WindowPlacement = {
  x: number;
  y: number;
  width: number | null;
  height: number | null;
  monitor: string | null;
};

export type AppConfig = {
  desktop?: DesktopPreferences;
  recipe?: Recipe;
  api_key: string;
  credential_ref?: string;
  api_key_storage: ApiKeyStorage;
  active_profile_id: string;
  model: string;
  source_lang: string;
  target_lang: string;
  hotkey: string;
  aura_mode_enabled: boolean;
  aura_guard_enabled: boolean;
  window_pinned: boolean;
  provider: Provider;
  api_base_url: string;
  available_models: string[];
  settings_window_placement: WindowPlacement | null;
  pinned_translation_placement: WindowPlacement | null;
  setup_completed: boolean;
  notifications_enabled: boolean;
};

export function createDefaultAppConfig(): AppConfig {
  return {
    api_key: '',
    api_key_storage: 'system',
    active_profile_id: 'default',
    model: 'deepseek-chat',
    source_lang: 'auto',
    target_lang: 'Chinese',
    hotkey: '',
    desktop: defaultDesktop(),
    recipe: defaultRecipe(),
    aura_mode_enabled: false,
    aura_guard_enabled: true,
    window_pinned: false,
    provider: 'deepseek',
    api_base_url: 'https://api.deepseek.com',
    available_models: ['deepseek-chat', 'deepseek-reasoner'],
    settings_window_placement: null,
    pinned_translation_placement: null,
    setup_completed: false,
    notifications_enabled: true,
  };
}

export function cloneAppConfig(config: AppConfig): AppConfig {
  return JSON.parse(JSON.stringify(config)) as AppConfig;
}

export type ApplicationRule = { name: string; enabled: boolean | null; trigger: string; profile: string };
export type ProxyPreference = { mode: 'system' | 'direct' } | { mode: 'custom'; url: string };
export function defaultDesktop() {
  return {
    language: 'zh-CN' as 'zh-CN' | 'en',
    version: 1, mode: 'aura', selection: 'off', modifier: 'Alt', delay: 300, font: 17, opacity: 96,
    face: 'system', dictionary: false, local_only: false, history: 'manual', days: 0, keep: 50,
    limit: 2000, default_on: true, rules: {} as Record<string, ApplicationRule>, theme: 'system',
    reduced: false, hide_on_close: true, check_updates: false, paused_until: 0,
    proxy: { mode: 'system' } as ProxyPreference,
  };
}
export type DesktopPreferences = ReturnType<typeof defaultDesktop>;
export function defaultRecipe() {
  return {preset: '', prompt: '', terms: '', second: '', stream: '', timeout: 0, args: [] as string[], env_name: '', approved: ''};
}
export type Recipe = ReturnType<typeof defaultRecipe> & {
  stdio_approval?: { command: string; args: string[]; env_name: string; use_api_key: boolean };
};
export type AutomaticTranslation = {config: AppConfig; text: string; icon: boolean; token: number; automatic: true};
