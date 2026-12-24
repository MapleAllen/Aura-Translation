import { describe, expect, it } from 'vitest';
import { asDraft, mergeDraft, termError, endpoint, serviceSummary, validAddress } from './dashboard';
import { createDefaultAppConfig } from './appConfig';
import { hostFor, providerLabel } from './hosts';

describe('desktop drafts', () => {
  it('only labels registered hosts and does not show arbitrary provider contents', () => {
    expect(hostFor('dsh')).toMatchObject({ recipient: 'DeepSeek', model: 'deepseek-flash' });
    expect(hostFor('constructor')).toBeUndefined();
    expect(hostFor('__proto__')).toBeUndefined();
    expect(providerLabel('private endpoint')).toBe('服务商');
  });
  it('accepts only the fixed Harness destination and respects local-only mode', () => {
    const config = asDraft(createDefaultAppConfig());
    config.provider = 'dsh';
    config.api_base_url = 'dsh://deepseek-account';
    config.model = 'deepseek-flash';
    expect(validAddress(config)).toBe(true);
    expect(serviceSummary(config).name).toBe('DeepSeek Harness');
    config.desktop.local_only = true;
    expect(serviceSummary(config).scope).toBe('仅本机策略已阻止');
    for (const api_base_url of ['http://127.0.0.1:8000', 'dsh://other', 'dsh://deepseek-account?q=1']) {
      expect(validAddress({ ...config, api_base_url })).toBe(false);
    }
  });
  it('keeps independent rule, recipe and global edits without mutating their snapshots', () => {
    const base = asDraft(createDefaultAppConfig()),
      draft = asDraft(base),
      latest = asDraft(base);
    draft.desktop.rules.one = { name: 'one', enabled: false, profile: '', trigger: '' };
    latest.desktop.rules.two = { name: 'two', enabled: null, profile: '', trigger: 'icon' };
    latest.desktop.paused_until = 123;
    draft.recipe.prompt = 'my prompt';
    latest.recipe.terms = 'one=一';
    const { merged, conflict } = mergeDraft(base, draft, latest);
    expect(conflict).toBe(false);
    expect(merged.recipe).toMatchObject({ terms: 'one=一', prompt: 'my prompt' });
    expect(merged.desktop.paused_until).toBe(123);
    expect(Object.keys(merged.desktop.rules).sort()).toEqual(['one', 'two']);
    merged.desktop.rules.one.name = 'changed';
    expect(draft.desktop.rules.one.name).toBe('one');
    expect(base.desktop.rules).toEqual({});
  });
  it('never combines approval or credentials from one destination with another', () => {
    const base = asDraft(createDefaultAppConfig()),
      draft = asDraft(base),
      latest = asDraft(base);
    draft.api_base_url = 'stdio:node';
    draft.provider = 'mcp';
    draft.recipe.approved = 'stdio:node';
    latest.recipe.args = ['changed'];
    latest.api_key = 'foreign';
    const { conflict, merged } = mergeDraft(base, draft, latest);
    expect(conflict).toBe(true);
    expect(merged.api_key).toBe('');
    expect(merged.recipe.args).toEqual([]);
  });
  it('uses a fixed service label even for custom or blocked destinations', () => {
    const config = asDraft(createDefaultAppConfig());
    config.provider = 'compatible';
    config.model = 'private.test/model';
    config.api_base_url = 'http://127.0.0.1:9988/private/path';
    config.recipe.preset = config.api_base_url;
    expect(serviceSummary(config)).toEqual({ name: '兼容接口', scope: '本机接口' });
    config.desktop.local_only = true;
    config.model = 'example:cloud';
    expect(serviceSummary(config).scope).toBe('仅本机策略已阻止');
    config.provider = 'mcp';
    config.api_base_url = 'stdio:my-private-command';
    expect(serviceSummary(config)).toEqual({ name: 'MCP', scope: '仅本机策略已阻止' });
  });

  it('only accepts service addresses supported by the desktop client', () => {
    const config = asDraft(createDefaultAppConfig());
    for (const address of ['https://', 'https://user:password@host', 'https://host/api?q', 'https://host/#x', 'stdio:tool']) {
      config.api_base_url = address;
      expect(validAddress(config)).toBe(false);
    }
    config.provider = 'mcp';
    expect(validAddress(config)).toBe(true);
    config.api_base_url = 'stdio:   ';
    expect(validAddress(config)).toBe(false);
  });

  it('previews one version only for the matching preset base', () => {
    const config = createDefaultAppConfig();
    for (const api_base_url of ['http://LOCALHOST:11434', 'http://LocalHost:11434/v1/']) {
      expect(endpoint({ ...config, provider: 'ollama', api_base_url }))
        .toBe('http://localhost:11434/v1/chat/completions');
    }
    for (const api_base_url of [
      'https://openrouter.ai:443/api',
      'https://OpenRouter.ai:443/api///',
      'https://OPENROUTER.ai/api/v1/chat/completions/',
    ]) {
      expect(endpoint({ ...config, provider: 'openrouter', api_base_url }))
        .toBe('https://openrouter.ai/api/v1/chat/completions');
    }
    expect(endpoint({ ...config, provider: 'compatible', api_base_url: 'https://openrouter.ai:443/api' }))
      .toBe('https://openrouter.ai/api/chat/completions');
  });

  it('normalizes completions and detects conflicting terms', () => {
    expect(
      endpoint({
        ...createDefaultAppConfig(),
        api_base_url: 'http://localhost:8000/v1/chat/completions/chat/completions/',
      }),
    ).toBe('http://localhost:8000/v1/chat/completions');
    expect(termError('Word = 甲\nword → 乙')).toBeTruthy();
  });
});
