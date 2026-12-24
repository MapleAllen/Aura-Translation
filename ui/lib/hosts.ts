import dsh from '../../plugins/dsh-aura-translation/adapter.json';
import { tr } from './i18n.svelte';

// Only descriptors shipped with the UI can supply account/recipient labels.
// A saved profile or pipe message cannot select an arbitrary endpoint.
const hosts = { dsh } as const;
export type HostId = keyof typeof hosts;

export function hostFor(provider: string) {
  return Object.hasOwn(hosts, provider) ? hosts[provider as HostId] : undefined;
}

export function hostForEndpoint(url: string) {
  return Object.values(hosts).find(host => host.endpoint === url);
}

export function providerLabel(provider: string) {
  switch (provider) {
    case 'deepseek': return 'DeepSeek';
    case 'openrouter': return 'OpenRouter';
    case 'ollama': return 'Ollama';
    case 'compatible': return tr('兼容接口');
    case 'mcp': return 'MCP';
    default: return hostFor(provider)?.name ?? tr('服务商');
  }
}
