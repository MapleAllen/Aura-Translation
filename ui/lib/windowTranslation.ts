import { invoke } from '@tauri-apps/api/core';
import type { AppConfig } from './appConfig';

export type WindowTranslationConfig = AppConfig & { historyStdioBinding?: string };

export function translateText(config: WindowTranslationConfig, text: string, requestId: number, options: {
  dispatchId?: number;
  automatic?: boolean;
  automaticToken?: number;
} = {}) {
  return invoke('translate_text', {
    text,
    sourceLang: config.source_lang,
    targetLang: config.target_lang,
    credentialRef: config.credential_ref ?? '',
    model: config.model,
    requestId,
    apiBaseUrl: config.api_base_url,
    provider: config.provider,
    profileId: config.active_profile_id,
    ...(config.historyStdioBinding ? { historyStdioBinding: config.historyStdioBinding } : {}),
    ...options,
  });
}
