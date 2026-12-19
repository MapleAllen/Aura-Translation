import baseEnglish from './locales/en.json';
import guestEnglish from './locales/guest.en.json';
import { guestTrialEnabled } from './buildFeatures';

const english: Record<string, string> = guestTrialEnabled ? { ...baseEnglish, ...guestEnglish } : baseEnglish;

export type InterfaceLanguage = 'zh-CN' | 'en';
let language = $state<InterfaceLanguage>('zh-CN');

export function setInterfaceLanguage(value?: string) {
  const selected = value === 'en' ? 'en' : 'zh-CN';
  language = selected;
  if (typeof document !== 'undefined') document.documentElement.lang = selected;
}

export function interfaceLanguage() {
  return language;
}

/** Translate owned UI labels only. Values inserted into a template are data,
 * and never pass back through the catalog, markup parser or replacement rules. */
export function tr(label: string, ...values: unknown[]): string {
  const template = language === 'en' && Object.hasOwn(english, label)
    ? english[label as keyof typeof english]
    : label;
  if (!values.length) return template;
  return template.replace(/\{(\d+)\}/g, (placeholder, i) =>
    Number(i) < values.length ? String(values[Number(i)]) : placeholder,
  );
}

/** Only handle known native status formats at the presentation boundary.
 * Do not normalize source text, provider output, identifiers or user labels. */
export function systemMessage(message: string): string {
  if (language !== 'en' || Object.hasOwn(english, message)) return tr(message);
  const probe = /^(DeepSeek|OpenRouter|Ollama|MCP|兼容服务) 的服务商测试成功，使用模型 (.+)。$/.exec(message);
  if (probe) return tr('{0} 的服务商测试成功，使用模型 {1}。', tr(probe[1]), probe[2]);
  const http = /^服务商(暂时无法处理请求|拒绝了请求)（HTTP (\d{3})）。/.exec(message);
  if (http) return http[1] === '暂时无法处理请求'
    ? tr('服务商暂时无法处理请求（HTTP {0}）。请稍后重试。', http[2])
    : tr('服务商拒绝了请求（HTTP {0}）。请检查服务设置后重试。', http[2]);
  const mcp = /^(MCP (?:握手失败|工具发现失败|工具调用失败)) · (.+)$/.exec(message);
  if (mcp) return tr(mcp[1]) + ' · ' + tr(mcp[2]);
  for (const suffix of ['可打开翻译窗口手动输入。', '请先配置翻译服务。']) {
    if (message.endsWith(suffix)) return tr(message.slice(0, -suffix.length)) + ' ' + tr(suffix);
  }
  return message;
}
