import { tr } from './i18n.svelte';
import {
  cloneAppConfig,
  defaultDesktop,
  defaultRecipe,
  type AppConfig,
  type DesktopPreferences,
  type Recipe,
} from './appConfig';

export type Draft = AppConfig & { desktop: DesktopPreferences; recipe: Recipe };
export function asDraft(config: AppConfig): Draft {
  const copy = cloneAppConfig(config);
  return {
    ...copy,
    desktop: { ...defaultDesktop(), ...copy.desktop },
    recipe: { ...defaultRecipe(), ...copy.recipe },
  };
}

export const pages = {
  overview: ['概览', 'layout-dashboard'],
  general: ['触发与显示', 'scan-text'],
  provider: ['服务连接', 'server'],
  profiles: ['翻译方案', 'layers'],
  history: ['历史记录', 'history'],
  apps: ['应用管理', 'panels-top-left'],
  privacy: ['隐私与安全', 'shield-check'],
  system: ['通用设置', 'settings-2'],
  about: ['关于', 'info'],
};
export type Page = keyof typeof pages;
export const triggers: Record<string, string> = {
  off: '关闭',
  instant: '选中即译',
  icon: '点击图标翻译',
  modifier: '按住指定键划词',
};
export type Application = { id: string; name: string; icon?: string };

export function isLocal(url: string) {
  try {
    const { hostname, protocol } = new URL(url);
    return (
      ['http:', 'https:'].includes(protocol) &&
      (hostname === 'localhost' || hostname === '[::1]' || /^127\.\d+\.\d+\.\d+$/.test(hostname))
    );
  } catch {
    return false;
  }
}
export function validAddress(config: Pick<AppConfig, 'provider' | 'api_base_url'>) {
  if (config.provider === 'dsh') return config.api_base_url === 'dsh://deepseek-account';
  const address = config.api_base_url.trim();
  if (config.provider === 'mcp' && address.startsWith('stdio:'))
    return !!address.slice(6).trim() && !/[\u0000-\u001f\u007f]/.test(address);
  try {
    const url = new URL(address);
    return ['http:', 'https:'].includes(url.protocol) && !url.username && !url.password && !/[?#]/.test(address);
  } catch {
    return false;
  }
}

export function blockedLocally(provider: string, url: string, model: string) {
  return !['ollama', 'compatible'].includes(provider) || !isLocal(url) || /[:-]cloud$/i.test(model.trim());
}

export function serviceApproved(config: Draft) {
  if (config.provider !== 'mcp') return true;
  const { approved, stdio_approval, args, env_name } = config.recipe;
  if (!approved || approved !== config.api_base_url) return false;
  if (!stdio_approval) return true;
  return (
    stdio_approval.command === approved &&
    stdio_approval.env_name === env_name &&
    stdio_approval.use_api_key === !!config.api_key.trim() &&
    stdio_approval.args.length === args.length &&
    stdio_approval.args.every((arg, i) => arg === args[i])
  );
}

// Overview labels come from a closed set. Custom endpoints, commands, model IDs
// and preset strings belong to service configuration, never overview text or titles.
export function serviceSummary(config: Pick<Draft, 'provider' | 'api_base_url' | 'model' | 'desktop'>) {
  const { provider, api_base_url, model } = config;
  const name = {
    ollama: 'Ollama',
    deepseek: 'DeepSeek',
    dsh: 'DeepSeek Harness',
    openrouter: 'OpenRouter',
    compatible: tr('兼容接口'),
    mcp: 'MCP',
  }[provider];
  if (config.desktop.local_only && blockedLocally(provider, api_base_url, model))
    return { name, scope: tr('仅本机策略已阻止') };
  if (provider === 'mcp' && api_base_url.startsWith('stdio:')) return { name, scope: tr('外部程序') };
  if (!validAddress(config)) return { name, scope: tr('待配置') };
  return { name, scope: isLocal(api_base_url) ? tr('本机接口') : tr('联网接口') };
}

export function destination(url: string) {
  if (url === 'dsh://deepseek-account') return 'DeepSeek Harness';
  if (url.startsWith('stdio:')) return url;
  try {
    const u = new URL(url);
    return u.origin + u.pathname;
  } catch {
    return tr('地址无效');
  }
}
export function endpoint(config: AppConfig) {
  let base = destination(config.api_base_url)
    .replace(/\/+$/, '')
    .replace(/(?:\/chat\/completions)+$/, '')
    .replace(/\/+$/, '');
  if (
    (config.provider === 'ollama' && base === 'http://localhost:11434') ||
    (config.provider === 'openrouter' && base === 'https://openrouter.ai/api')
  )
    base += '/v1';
  return base + '/chat/completions';
}

export function termError(terms: string) {
  const seen = new Map<string, string>();
  for (const line of terms.split('\n')) {
    if (!line.trim()) continue;
    const i = line.includes('=') ? line.indexOf('=') : line.indexOf('→');
    const key = line.slice(0, i).trim().toLowerCase();
    const value = line.slice(i + 1).trim();
    if (i < 1 || !key || !value) return tr('请按「原词 = 译词」逐行填写术语。');
    if (seen.has(key) && seen.get(key) !== value) return tr('同一术语有多个译法，请保留一个。');
    seen.set(key, value);
  }
  return '';
}

// Keep credentials, address and MCP authorization in one conflict group.
// Different apps and independent preferences may be edited concurrently.
export function mergeDraft(base: Draft, draft: Draft, current: Draft, globalsOnly = false) {
  const merged = asDraft(current);
  let dirty = false,
    conflict = false;
  function group<T>(a: T, b: T, c: T, assign: () => void) {
    const initial = JSON.stringify(a),
      edit = JSON.stringify(b),
      latest = JSON.stringify(c);
    if (initial === edit) return;
    dirty = true;
    if (initial !== latest && edit !== latest) conflict = true;
    assign();
  }
  function fields<T extends object>(a: T, b: T, c: T, out: T, keys: (keyof T)[]) {
    for (const k of keys)
      group(a[k], b[k], c[k], () => {
        if (b[k] === undefined) delete out[k];
        else out[k] = JSON.parse(JSON.stringify(b[k]));
      });
  }
  fields(base, draft, current, merged, [
    'hotkey',
    'aura_mode_enabled',
    'aura_guard_enabled',
    'window_pinned',
    'notifications_enabled',
  ]);
  fields(
    base.desktop,
    draft.desktop,
    current.desktop,
    merged.desktop,
    (Object.keys(defaultDesktop()) as (keyof DesktopPreferences)[]).filter((k) => k !== 'rules'),
  );
  fields(base.desktop.rules, draft.desktop.rules, current.desktop.rules, merged.desktop.rules, [
    ...new Set([...Object.keys(base.desktop.rules), ...Object.keys(draft.desktop.rules)]),
  ]);
  if (!globalsOnly) {
    const service = (c: Draft) => [
      c.active_profile_id,
      c.provider,
      c.api_base_url,
      c.model,
      c.api_key,
      c.api_key_storage,
      c.available_models,
      c.recipe.args,
      c.recipe.env_name,
      c.recipe.approved,
      c.recipe.stdio_approval,
      c.recipe.preset,
    ];
    group(service(base), service(draft), service(current), () => {
      const d = asDraft(draft);
      for (const key of [
        'active_profile_id',
        'provider',
        'api_base_url',
        'model',
        'api_key',
        'api_key_storage',
        'available_models',
      ] as const)
        Object.assign(merged, { [key]: d[key] });
      Object.assign(merged.recipe, {
        args: d.recipe.args,
        env_name: d.recipe.env_name,
        approved: d.recipe.approved,
        stdio_approval: d.recipe.stdio_approval,
        preset: d.recipe.preset,
      });
    });
    const languages = (c: Draft) => [c.source_lang, c.target_lang, c.recipe.second];
    group(languages(base), languages(draft), languages(current), () => {
      merged.source_lang = draft.source_lang;
      merged.target_lang = draft.target_lang;
      merged.recipe.second = draft.recipe.second;
    });
    fields(base.recipe, draft.recipe, current.recipe, merged.recipe, [
      'prompt',
      'terms',
      'stream',
      'timeout',
    ]);
  }
  return { merged, dirty, conflict };
}
