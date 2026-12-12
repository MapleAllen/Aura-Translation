import type { AppConfig, Provider } from './appConfig';
import { invoke } from '@tauri-apps/api/core';
import { blockedLocally, validAddress } from './dashboard';

export function replayBlocked(
  current?: AppConfig,
  service?: TranslationHistoryEntry | AppConfig,
) {
  if (!service || !validAddress(service) || ('id' in service && unverifiedStdio(service))) return true;
  return !!current?.desktop?.local_only &&
    blockedLocally(service.provider, service.api_base_url, service.model);
}

export function replayDestination({ active_profile_id, provider, api_base_url, model }: AppConfig) {
  return { active_profile_id, provider, api_base_url, model };
}

export type ReplayDestination = ReturnType<typeof replayDestination> & { stdio_binding?: string };

export function unverifiedStdio(entry: TranslationHistoryEntry) {
  return entry.provider === 'mcp' && entry.api_base_url.startsWith('stdio:') &&
    !/^v1:[a-f0-9]{64}$/.test(entry.stdio_binding ?? '');
}

export function stdioLaunch(config: AppConfig) {
  if (config.provider !== 'mcp' || !config.api_base_url.startsWith('stdio:')) return undefined;
  return JSON.stringify([config.api_base_url, config.model, config.recipe?.args ?? [], config.recipe?.env_name ?? '']);
}

export async function stdioBinding(launch: string) {
  const hash = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(launch));
  return 'v1:' + Array.from(new Uint8Array(hash), (b) => b.toString(16).padStart(2, '0')).join('');
}

export async function replayHistory(entryId: string, retryWithOriginal: boolean, config: AppConfig) {
  const approvedCurrent: ReplayDestination = replayDestination(config);
  const launch = stdioLaunch(config);
  if (launch) approvedCurrent.stdio_binding = await stdioBinding(launch);
  return invoke('replay_translation_history_entry', { entryId, retryWithOriginal, approvedCurrent });
}

export function matchesDestination(approved: ReplayDestination, current: AppConfig) {
  return approved.active_profile_id === current.active_profile_id && approved.provider === current.provider &&
    approved.api_base_url === current.api_base_url && approved.model === current.model;
}

export type TranslationHistoryStatus = 'success' | 'error';

export type TranslationUsage = {
  prompt_tokens: number;
  completion_tokens: number;
  total_tokens: number;
};

export type TranslationHistoryEntry = {
  id: string;
  source_text: string;
  translated_text: string;
  error_message: string | null;
  source_lang: string;
  target_lang: string;
  provider: Provider;
  model: string;
  api_base_url: string;
  profile_id: string | null;
  stdio_binding?: string;
  usage: TranslationUsage | null;
  status: TranslationHistoryStatus;
  created_at_ms: number;
};

export function formatHistoryTimestamp(timestampMs: number) {
  return new Date(timestampMs).toLocaleString();
}

export function formatTokenCount(tokenCount: number) {
  return tokenCount.toLocaleString();
}
