import { afterEach, expect, it } from 'vitest';
import { setInterfaceLanguage, tr, systemMessage } from './i18n.svelte';
import english from './locales/en.json';
import guestEnglish from './locales/guest.en.json';
import sharedCases from './i18n.cases.json';

afterEach(() => setInterfaceLanguage('zh-CN'));

it.each(sharedCases)('Rust / Svelte parity · $op · $lang · $input', ({ op, lang, input, args, expected }) => {
  setInterfaceLanguage(lang);
  expect(op === 'tr' ? tr(input, ...args) : systemMessage(input)).toBe(expected);
});

it('only loads the online guest catalog for opted-in builds', () => {
  expect(Object.hasOwn(english, 'Aura 在线试译')).toBe(false);
  setInterfaceLanguage('en');
  expect(tr('Aura 在线试译')).toBe('Aura online trial');
  expect(tr('保存并试译示例')).toBe('Save and try a sample');
});

it('preserves every template argument and treats interpolated data as literal text', () => {
  const placeholders = (text: string) => text.match(/\{\d+\}/g)?.sort() ?? [];
  for (const [key, label] of Object.entries({ ...english, ...guestEnglish })) {
    expect(label.trim(), key).toBeTruthy();
    expect(placeholders(label), key).toEqual(placeholders(key));
  }
  setInterfaceLanguage('en');
  expect(tr('删除配置方案 {0}', '通用设置 $& {0}')).toBe('Delete profile 通用设置 $& {0}');
  expect(tr('constructor')).toBe('constructor');
  expect(tr('unknown')).toBe('unknown');
});

it('keeps dynamic provider values intact in English and handles known failure wrappers', () => {
  setInterfaceLanguage('en');
  expect(systemMessage('DeepSeek 的服务商测试成功，使用模型 通用设置。')).toContain('通用设置');
  expect(systemMessage('DeepSeek 的服务商测试成功，使用模型 通用设置。')).toContain('succeeded');
  expect(systemMessage('MCP 握手失败 · MCP 响应超限')).toBe('MCP handshake failed · MCP response too large.');
  expect(systemMessage('服务商拒绝了请求（HTTP 409）。请检查服务设置后重试。')).toContain('HTTP 409');
  expect(systemMessage('当前窗口以管理员权限运行，Aura 无法直接读取选区。可打开翻译窗口手动输入。')).toMatch(/administrator.*translation window/);
  setInterfaceLanguage('other');
  expect(tr('通用设置')).toBe('通用设置');
});
