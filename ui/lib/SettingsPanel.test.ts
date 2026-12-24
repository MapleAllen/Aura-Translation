import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { tick } from 'svelte';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createDefaultAppConfig, defaultDesktop, defaultRecipe } from './appConfig';
import SettingsPanel from './SettingsPanel.svelte';

const invokeMock = vi.fn();

vi.mock('@tauri-apps/api/core', () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

const baseConfig = {
  desktop:defaultDesktop(),recipe:defaultRecipe(),
  api_key: 'sk-test',
  api_key_storage: 'system',
  active_profile_id: 'default',
  model: 'deepseek-chat',
  source_lang: 'auto',
  target_lang: 'Chinese',
  hotkey: 'CmdOrCtrl+T',
  aura_mode_enabled: false,
  aura_guard_enabled: true,
  window_pinned: false,
  provider: 'deepseek',
  api_base_url: 'https://api.deepseek.com',
  available_models: ['deepseek-chat', 'deepseek-reasoner'],
  settings_window_placement: null,
  pinned_translation_placement: null,
  setup_completed: true,
  notifications_enabled: true,
};

const desktopCapabilities = {
  backup: true,
  aura_mode: 'ready',
  global_shortcut: 'ready',
  manual_translation_in_settings: false,
};

const waylandCapabilities = {
  backup: false,
  aura_mode: 'unsupported',
  global_shortcut: 'unsupported',
  manual_translation_in_settings: true,
};

const readyStatus = {
  level: 'ready',
  summary: 'Aura 已准备好使用 DeepSeek 和模型 deepseek-chat 翻译。',
  can_translate_now: true,
  checklist: [
    { code: 'provider', label: '服务商：DeepSeek', ok: true },
    { code: 'base_url', label: 'API 地址已配置', ok: true },
    { code: 'model', label: '默认模型已选择', ok: true },
    { code: 'api_key', label: 'API Key 已保存', ok: true },
  ],
};

const needsSetupStatus = {
  level: 'needs_setup',
  summary: '请保存 API Key；如果想使用本地服务商，可以切换到 Ollama。',
  can_translate_now: false,
  checklist: [
    { code: 'provider', label: '服务商：DeepSeek', ok: true },
    { code: 'base_url', label: 'API 地址已配置', ok: true },
    { code: 'model', label: '默认模型已选择', ok: true },
    { code: 'api_key', label: 'API Key 已保存', ok: false },
  ],
};

const baseHistoryEntries = [
  {
    id: 'history-1',
    source_text: 'Hello world',
    translated_text: '你好，世界',
    error_message: null,
    source_lang: 'English',
    target_lang: 'Chinese',
    provider: 'deepseek',
    model: 'deepseek-chat',
    api_base_url: 'https://api.deepseek.com',
    profile_id: 'default',
    usage: {
      prompt_tokens: 9,
      completion_tokens: 4,
      total_tokens: 13,
    },
    status: 'success',
    created_at_ms: 1_717_171_717_000,
  },
];

const baseProfileStore = {
  active_profile_id: 'default',
  profiles: [
    {
      id: 'default',
      name: 'Default',
      api_key: '',
      api_key_storage: 'system',
      model: 'deepseek-chat',
      source_lang: 'auto',
      target_lang: 'Chinese',
      provider: 'deepseek',
      api_base_url: 'https://api.deepseek.com',
      available_models: ['deepseek-chat', 'deepseek-reasoner'],
    },
  ],
};

function snapshot(config = baseConfig, profiles = baseProfileStore, runtimeStatus = readyStatus, revision = 1) {
  return { config, profiles, runtime_status: runtimeStatus, revision, hotkey_registered: true };
}

type FixtureSnapshot = ReturnType<typeof snapshot>;
type SettingsEventHandler = (event: { payload: typeof baseConfig }) => void;
type EventSubscription =
  | [event: 'update-status', listener: () => void]
  | [event: 'config-updated', listener: SettingsEventHandler]
  | [event: 'translation-history-changed', listener: () => void];

let persisted: FixtureSnapshot;
let settingsUpdated: SettingsEventHandler | undefined;
let historyChanged: (() => void) | undefined;
let systemCapabilities: typeof desktopCapabilities & { updater?: boolean };
let guestTrialAvailable: boolean;

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn((...[event, listener]: EventSubscription) => {
    if (event === 'update-status') return Promise.resolve(() => {});
    if (event === 'translation-history-changed') {
      historyChanged = listener;
      return Promise.resolve(() => {
        if (historyChanged === listener) historyChanged = undefined;
      });
    }

    settingsUpdated = listener;
    return Promise.resolve(() => {
      if (settingsUpdated === listener) settingsUpdated = undefined;
    });
  }),
}));

function setPersisted(next: FixtureSnapshot, emit = true) {
  persisted = next;
  if (emit) settingsUpdated?.({ payload: next.config });
}

function overrideCommand(command: string, respond: (payload?: InvokePayload) => unknown) {
  const fallback = invokeMock.getMockImplementation()!;
  invokeMock.mockImplementation((name: string, payload?: InvokePayload) => {
    return name === command ? respond(payload) : fallback(name, payload);
  });
}

type InvokePayload = {
  provider?: string;
  config?: typeof baseConfig;
  name?: string;
  profileId?: string;
  expectedRevision?: number;
};

const alternateConfig = {
  ...baseConfig,
  active_profile_id: 'alternate',
  model: 'other-model',
  api_base_url: 'http://127.0.0.1:8001/v1',
};

function withBothProfiles(config: typeof baseConfig, revision: number) {
  return snapshot(config, {
    active_profile_id: config.active_profile_id,
    profiles: [
      ...baseProfileStore.profiles,
      { ...baseProfileStore.profiles[0], id: 'alternate', name: '第二方案', model: alternateConfig.model },
    ],
  }, readyStatus, revision);
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((complete, fail) => {
    resolve = complete;
    reject = fail;
  });
  return { promise, resolve, reject };
}

function renderPanel(props: { hotkeyConflictMessage?: string; onsaved?: (config: unknown) => void } = {}) {
  return render(SettingsPanel, {
    visible: true,
    onclose: () => {},
    hotkeyConflictMessage: props.hotkeyConflictMessage ?? '',
    onsaved: props.onsaved,
  });
}

async function openSection(section: 'overview'|'apps'|'system'|'privacy'|'general' | 'provider' | 'profiles' | 'history' | 'about') {
  await fireEvent.click(await screen.findByTestId(`settings-nav-${section}`));
}

describe('SettingsPanel', () => {
  beforeEach(() => {
    Object.assign(HTMLDialogElement.prototype,{
      showModal(this:HTMLDialogElement){this.setAttribute('open','')},
      close(this:HTMLDialogElement){this.removeAttribute('open')}
    });
    invokeMock.mockReset();
    persisted = structuredClone(snapshot());
    settingsUpdated = undefined;
    historyChanged = undefined;
    systemCapabilities = desktopCapabilities;
    guestTrialAvailable = false;
    invokeMock.mockImplementation((command: string, payload?: InvokePayload) => {
      switch (command) {
        case 'get_settings_snapshot':
          return Promise.resolve(persisted);
        case 'get_system_capabilities':
          return Promise.resolve(systemCapabilities);
        case 'get_guest_trial_status':
          return Promise.resolve({ available: guestTrialAvailable, max_characters: 500 });
        case 'get_translation_history':
          return Promise.resolve(baseHistoryEntries);
        case 'get_autostart':
          return Promise.resolve({ enabled: false, registered: false, stale: false, blocked: false });
        case 'applications':
          return Promise.resolve([]);
        case 'get_provider_defaults':
          if (payload?.provider === 'ollama') {
            return Promise.resolve({
              base_url: 'http://localhost:11434/v1',
              models: ['qwen2.5'],
            });
          }
          return Promise.resolve({
            base_url: 'https://api.deepseek.com',
            models: ['deepseek-chat', 'deepseek-reasoner'],
          });
        case 'save_config': {
          if (payload?.expectedRevision !== persisted.revision || !payload.config) {
            return Promise.reject('settings_conflict');
          }
          setPersisted({ ...persisted, config: payload.config, revision: persisted.revision + 1 });
          return Promise.resolve(persisted);
        }
        case 'probe_provider':
          return Promise.resolve({
            ok: true,
            message: `${payload?.config?.provider ?? 'deepseek'} 的服务商测试成功。`,
          });
        case 'load_provider_api_key':
          return Promise.resolve('sk-loaded');
        case 'replay_translation_history_entry':
          return Promise.resolve(undefined);
        case 'copy_translation_history_entry':
          return Promise.resolve(undefined);
        case 'delete_translation_history_entry':
          return Promise.resolve([]);
        case 'clear_translation_history':
          return Promise.resolve([]);
        case 'create_translation_profile':
          return Promise.resolve(persisted);
        case 'rename_translation_profile':
        case 'activate_translation_profile':
        case 'delete_translation_profile':
          return Promise.resolve(baseProfileStore);
        default:
          return Promise.resolve(undefined);
      }
    });
  });

  it('keeps Harness translation opt-in and delegates account, startup and updates to DSH', async () => {
    const config = {
      ...baseConfig,
      api_key: '',
      provider: 'dsh',
      api_base_url: 'dsh://deepseek-account',
      model: 'deepseek-flash',
      available_models: ['deepseek-flash'],
      setup_completed: false,
      desktop: { ...defaultDesktop(), local_only: true },
    };
    persisted = snapshot(config, baseProfileStore, { ...needsSetupStatus, summary: '账号翻译已暂停' });
    renderPanel();
    const service = await screen.findByTestId('harness-service');
    expect(within(service).getByText('DeepSeek Flash')).toBeInTheDocument();
    expect(screen.queryByLabelText('API 地址')).not.toBeInTheDocument();
    expect(screen.queryByLabelText('服务商')).not.toBeInTheDocument();
    expect(screen.getByTestId('probe-provider-button')).toBeDisabled();
    await fireEvent.click(within(service).getByRole('button', { name: '允许账号翻译' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText(/当前账号余额/)).toBeVisible();
    expect(persisted.config.desktop.local_only).toBe(true);
    await fireEvent.click(within(dialog).getByRole('button', { name: '允许账号翻译' }));
    await waitFor(() => expect(screen.getByTestId('probe-provider-button')).toBeEnabled());
    expect(persisted.config.desktop.local_only).toBe(false);
    await fireEvent.click(screen.getByTestId('probe-provider-button'));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('probe_provider',
      expect.objectContaining({ config: expect.objectContaining({ provider: 'dsh', api_key: '' }) })));
    await openSection('system');
    expect(await screen.findByText(/随 Harness 插件启停/)).toBeVisible();
    await openSection('about');
    expect(await screen.findByText(/更新 Aura 插件/)).toBeVisible();
    const commands = invokeMock.mock.calls.map(([command]) => command);
    for (const command of ['get_autostart', 'set_autostart', 'update_status', 'trial_translate', 'load_provider_api_key']) {
      expect(commands).not.toContain(command);
    }
  });

  it('loads the nine permanent settings categories', async () => {
    renderPanel({
      hotkeyConflictMessage: '无法注册 "Alt+Shift+T"：已被占用。',
    });

    const nav = await screen.findByRole('navigation', { name: '设置类别' });
    expect(within(nav).getAllByRole('button').map((button) => button.textContent?.trim())).toEqual([
      '概览','触发与显示','服务连接','翻译方案','历史记录','应用管理','隐私与安全','通用设置','关于',
    ]);
    expect(screen.getByTestId('settings-nav-overview')).toHaveAttribute('aria-pressed', 'true');
    expect(await screen.findByRole('heading', { name: '概览' })).toBeInTheDocument();
    expect(invokeMock).toHaveBeenCalledWith('get_settings_snapshot');
    expect(invokeMock).toHaveBeenCalledWith('get_guest_trial_status');
    expect(invokeMock).not.toHaveBeenCalledWith('get_translation_history');
    expect(historyChanged).toBeUndefined();
    expect(screen.queryByText('最近翻译')).not.toBeInTheDocument();

    await fireEvent.click(screen.getByTestId('settings-nav-provider'));
    expect(screen.getByTestId('settings-nav-provider')).toHaveAttribute('aria-pressed', 'true');

    await openSection('history');
    expect(await screen.findByTestId('history-list')).toHaveTextContent('Hello world');
    expect(invokeMock).toHaveBeenCalledWith('get_translation_history');

    await openSection('profiles');
    expect(await screen.findByTestId('profile-list')).toHaveTextContent('Default');
  });

  it('groups the overview into two lists and keeps navigation usable with a compact rail', async () => {
    overrideCommand('applications', () => [{ id: 'reader', name: 'Reader' }, { id: 'code', name: 'Editor' }]);
    persisted = snapshot({
      ...baseConfig, desktop: { ...defaultDesktop(), selection: 'modifier', modifier: 'Shift',
        rules: { code: { enabled: false, trigger: '', profile: '', name: 'Editor' } } },
    });
    const { container } = renderPanel();
    const home = within(await screen.findByTestId('dashboard-overview'));
    expect(home.getAllByRole('region').map((group) => within(group).getByRole('heading').textContent))
      .toEqual(['自动翻译', '翻译配置']);
    expect(home.getByRole('status')).toHaveTextContent('已开启');
    expect(home.getByText('按住 Shift 划词')).toBeVisible();
    expect(await home.findByText('已允许 1 / 2 个应用')).toBeVisible();
    expect(home.getByText('自动检测 → 中文')).toBeVisible();
    expect(container.querySelector('.hero, .summary, .railfoot')).toBeNull();
    const collapse = screen.getByRole('button', { name: '收起侧栏' });
    expect(collapse.closest('[data-tauri-drag-region]')).toBeNull();
    await fireEvent.click(collapse);
    expect(screen.getByRole('button', { name: '展开侧栏' })).toHaveAttribute('aria-expanded', 'false');
    await fireEvent.click(home.getByRole('button', { name: /应用范围/ }));
    expect(screen.getByRole('heading', { name: '应用管理' })).toBeVisible();
    await openSection('overview');
    await fireEvent.click(screen.getByRole('button', { name: /语言方向/ }));
    expect(screen.getByTestId('settings-nav-profiles')).toHaveAttribute('aria-pressed', 'true');
    await openSection('overview');
    await fireEvent.click(screen.getByRole('button', { name: /翻译服务/ }));
    expect(screen.getByTestId('settings-nav-provider')).toHaveAttribute('aria-pressed', 'true');
    expect(invokeMock).not.toHaveBeenCalledWith('save_config', expect.anything());
  });

  it('does not report automatic translation as enabled when all detected apps are excluded', async () => {
    overrideCommand('applications', () => [{ id: 'code', name: 'Editor' }]);
    persisted = snapshot({
      ...baseConfig, desktop: { ...defaultDesktop(), selection: 'instant',
        rules: { code: { enabled: false, trigger: '', profile: '', name: 'Editor' } } },
    });
    renderPanel();
    expect(await screen.findByText('未允许任何应用')).toBeVisible();
    expect(screen.getByText('已允许 0 / 1 个应用')).toBeVisible();
    expect(screen.queryByRole('button', { name: '暂停翻译' })).toBeNull();
    await fireEvent.click(screen.getByRole('button', { name: '选择应用' }));
    expect(screen.getByTestId('settings-nav-apps')).toHaveAttribute('aria-pressed', 'true');
  });

  it('keeps the overview mode and local-only restriction intact after a failed save', async () => {
    const local = { ...alternateConfig, provider: 'ollama', desktop: { ...defaultDesktop(), local_only: true } };
    persisted = withBothProfiles(local, 1);
    persisted.profiles.profiles[1] = {
      ...persisted.profiles.profiles[1], provider: local.provider, api_base_url: local.api_base_url,
    };
    overrideCommand('save_config', () => Promise.reject('write failed'));
    renderPanel();
    await fireEvent.click(await screen.findByRole('button', { name: '双语窗口' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('已保留原值');
    expect(screen.getByRole('button', { name: 'Aura 浮窗' })).toHaveAttribute('aria-pressed', 'true');
    await fireEvent.click(screen.getByRole('button', { name: /当前方案/ }));
    expect(screen.getByRole('button', { name: /Default.*仅本机策略已阻止/ })).toBeDisabled();
    expect(invokeMock).not.toHaveBeenCalledWith('activate_translation_profile', expect.anything());
  });

  it('keeps overview actions independent of unsaved service edits and obtains selection consent', async () => {
    renderPanel();
    await openSection('provider');
    await fireEvent.input(await screen.findByLabelText('模型'), { target: { value: 'draft-model' } });
    await openSection('overview');
    await fireEvent.click(screen.getByRole('button', { name: '双语窗口' }));
    expect(persisted.config.desktop.mode).toBe('normal');
    await fireEvent.click(screen.getByRole('button', { name: /划词翻译/ }));
    await fireEvent.click(screen.getByRole('button', { name: '选中即译' }));
    expect(screen.getByRole('dialog')).toHaveTextContent('api.deepseek.com');
    expect(persisted.config.desktop.selection).toBe('off');
    await fireEvent.click(screen.getByRole('button', { name: '启用划词' }));
    await fireEvent.click(screen.getByRole('button', { name: /复制后翻译/ }));
    await fireEvent.click(screen.getByRole('button', { name: '启用复制后翻译' }));
    expect(persisted.config).toMatchObject({
      model: baseConfig.model, aura_mode_enabled: true, desktop: { selection: 'instant', mode: 'normal' },
    });
    await fireEvent.click(screen.getByRole('button', { name: '暂停翻译' }));
    await fireEvent.click(screen.getByText('直到恢复'));
    expect(screen.getByRole('status')).toHaveTextContent('已暂停');
    expect(screen.getByRole('button', { name: '打开翻译' })).toBeEnabled();
    await fireEvent.click(screen.getByRole('button', { name: '恢复翻译' }));
    expect(persisted.config.desktop.paused_until).toBe(0);
    await openSection('provider');
    expect(screen.getByLabelText('模型')).toHaveValue('draft-model');
  });

  it('confirms remote profile activation, rejects stale choices and hides private service fields', async () => {
    persisted = withBothProfiles(baseConfig, 1);
    overrideCommand('activate_translation_profile', () => {
      setPersisted(withBothProfiles(alternateConfig, 3));
      return persisted.profiles;
    });
    renderPanel();
    await fireEvent.click(await screen.findByRole('button', { name: /当前方案/ }));
    expect(screen.getByRole('dialog').innerHTML).not.toMatch(/api\.deepseek|other-model|sk-test/);
    await fireEvent.click(screen.getByRole('button', { name: /第二方案/ }));
    expect(screen.getByRole('dialog')).toHaveTextContent('联网接口');
    setPersisted(withBothProfiles(baseConfig, 2));
    expect(await screen.findByRole('alert')).toHaveTextContent('设置已变更');
    expect(screen.queryByText('确认切换')).toBeNull();
    expect(invokeMock).not.toHaveBeenCalledWith('activate_translation_profile', expect.anything());
    await fireEvent.click(screen.getByText('取消'));
    await fireEvent.click(screen.getByRole('button', { name: /当前方案/ }));
    await fireEvent.click(screen.getByRole('button', { name: /第二方案/ }));
    await fireEvent.click(screen.getByText('确认切换'));
    expect(invokeMock).toHaveBeenCalledWith('activate_translation_profile', { profileId: 'alternate' });
    expect(await screen.findByRole('button', { name: /当前方案.*第二方案/ })).toBeVisible();
  });

  it('keeps endpoints, commands, model IDs and history out of the overview, including attributes', async () => {
    persisted = snapshot({
      ...baseConfig,
      api_base_url: 'https://private.example.test:8123/sensitive-path',
      provider: 'compatible',
      model: 'hidden-model',
      recipe: { ...defaultRecipe(), preset: 'private.example.test' },
    });
    renderPanel();
    await screen.findByText('联网接口');
    const workspace = screen.getByTestId('settings-workspace');
    expect(workspace.innerHTML).not.toMatch(/private\.example|sensitive-path|hidden-model|Hello world/);
    expect(screen.queryByTestId('history-list')).toBeNull();
    expect(historyChanged).toBeUndefined();
    expect(invokeMock).not.toHaveBeenCalledWith('get_translation_history');
    await openSection('history');
    expect(await screen.findByTestId('history-list')).toBeVisible();
    await openSection('overview');
    expect(historyChanged).toBeUndefined();
    setPersisted(snapshot({ ...baseConfig, provider: 'mcp', api_base_url: 'stdio:private-tool' }, baseProfileStore, readyStatus, 2));
    await screen.findByText('外部程序');
    expect(workspace.innerHTML).not.toMatch(/private-tool|Hello world|你好，世界/);
    expect(invokeMock.mock.calls.filter(([command]) => command === 'get_translation_history')).toHaveLength(1);
  });

  it('routes the tray selection entry to translation mode even during initial load', async () => {
    const pending = deferred<FixtureSnapshot>();
    overrideCommand('get_settings_snapshot', () => pending.promise);
    const { component } = renderPanel();
    component.openPage('general');
    pending.resolve(persisted);
    expect(await screen.findByLabelText('划词翻译')).toHaveValue('off');
    expect(screen.getByTestId('settings-nav-general')).toHaveAttribute('aria-pressed', 'true');
    expect(invokeMock).not.toHaveBeenCalledWith('get_translation_history');
    expect(invokeMock).not.toHaveBeenCalledWith('save_config', expect.anything());
  });

  it('dismisses a pending selection prompt including its destination on tray navigation', async () => {
    const { component, container } = renderPanel();
    await openSection('general');
    await fireEvent.change(await screen.findByLabelText('划词翻译'), { target: { value: 'instant' } });
    expect(screen.getByRole('dialog')).toHaveTextContent('api.deepseek.com');
    component.openPage('overview');
    await tick();
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(container.innerHTML).not.toContain('api.deepseek.com');
    expect(invokeMock).not.toHaveBeenCalledWith('save_config', expect.anything());
  });

  it('keeps pending history reads, mutations and copy errors on the history page', async () => {
    const copy = deferred<void>();
    const deletion = deferred<typeof baseHistoryEntries>();
    const stale = deferred<typeof baseHistoryEntries>();
    overrideCommand('copy_translation_history_entry', () => copy.promise);
    overrideCommand('delete_translation_history_entry', () => deletion.promise);
    renderPanel();
    await openSection('history');
    await screen.findByTestId('history-list');
    overrideCommand('get_translation_history', () => stale.promise);
    historyChanged?.();
    await fireEvent.click(screen.getByTestId('history-copy-history-1'));
    await fireEvent.click(screen.getByTestId('history-delete-history-1'));
    await fireEvent.click(screen.getByTestId('confirm-delete-history-1'));
    historyChanged?.();
    await openSection('overview');
    copy.reject('synthetic failure');
    deletion.resolve(baseHistoryEntries);
    stale.resolve(baseHistoryEntries);
    await Promise.allSettled([copy.promise, deletion.promise, stale.promise]);
    await tick();
    expect(screen.queryByRole('alert')).toBeNull();
    expect(screen.queryByText('Hello world')).toBeNull();
    expect(invokeMock.mock.calls.filter(([command]) => command === 'get_translation_history')).toHaveLength(2);
    const next = deferred<typeof baseHistoryEntries>();
    overrideCommand('get_translation_history', () => next.promise);
    await openSection('history');
    expect(screen.queryByText('Hello world')).toBeNull();
    next.resolve([]);
    expect(await screen.findByTestId('history-empty')).toBeVisible();
  });

  it('keeps the close button outside the draggable title region', async () => {
    const { container } = renderPanel();

    const closeButton = container.querySelector('button[aria-label="关闭设置"]');
    expect(closeButton).not.toBeNull();
    if (!closeButton) {
      throw new Error('Expected the settings close button to be rendered.');
    }
    expect(closeButton.closest('[data-tauri-drag-region]')).toBeNull();
  });

  it('hides API key storage messaging for ollama', async () => {
    persisted = snapshot({
      ...baseConfig,
      api_key: '',
      model: 'qwen2.5',
      provider: 'ollama',
      api_base_url: 'http://localhost:11434/v1',
      available_models: ['qwen2.5'],
    });

    renderPanel();
    await openSection('provider');

    await waitFor(() => {
      expect(screen.queryByTestId('plaintext-api-key-warning')).not.toBeInTheDocument();
      expect(screen.queryByTestId('system-api-key-storage-note')).not.toBeInTheDocument();
    });
  });

  it('shows the recovery instruction without printing credentials after a failed rollback', async () => {
    const message = '系统凭据库与配置未能同步，已暂停读取该凭据。请在翻译服务中重新填写并保存。';
    const replacement = 'synthetic-replacement';
    overrideCommand('save_config', () => Promise.reject(message));
    const log = vi.spyOn(console, 'error').mockImplementation(() => {});
    try {
      renderPanel();
      await openSection('provider');
      const key = await screen.findByLabelText('API Key', { exact: true });
      await fireEvent.input(key, { target: { value: replacement } });
      await fireEvent.click(screen.getByRole('button', { name: '保存设置' }));
      expect(await screen.findByTestId('save-error-message')).toHaveTextContent(message);
      expect(key).toHaveAttribute('type', 'password');
      for (const value of [baseConfig.api_key, replacement]) {
        expect(document.body.textContent).not.toContain(value);
        expect(JSON.stringify(log.mock.calls)).not.toContain(value);
      }
    } finally {
      log.mockRestore();
    }
  });

  it('shows credential recovery on reopening even if the service accepts anonymous requests', async () => {
    const message = '系统凭据库与配置未能同步，已暂停读取该凭据。请在翻译服务中重新填写并保存。';
    const current = snapshot({
      ...baseConfig, provider: 'compatible', api_key: '', api_base_url: 'http://127.0.0.1:8111/v1',
    });
    guestTrialAvailable = true;
    const interrupted = { ...current, credential_warning: message };
    persisted = interrupted;
    renderPanel();
    await screen.findByTestId('settings-nav-overview');
    await waitFor(() => expect(screen.queryByText('正在加载设置…')).toBeNull());
    expect(screen.queryByText(message)).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: '服务连接' })).toBeVisible();
    await openSection('overview');
    expect(screen.getByText(message)).toBeVisible();
    setPersisted({ ...interrupted, runtime_status: needsSetupStatus, revision: 2 });
    await screen.findByText('待配置');
    expect(screen.queryByRole('button', { name: /在线试译/ })).toBeNull();
    await fireEvent.click(screen.getByRole('button', { name: '配置翻译服务' }));
    await fireEvent.input(screen.getByLabelText('API Key'), { target: { value: 'synthetic-recovery' } });
    overrideCommand('save_config', () => Promise.resolve({ ...current, revision: 3 }));
    await fireEvent.click(screen.getByRole('button', { name: '保存设置' }));
    await waitFor(() => expect(screen.queryByText(message)).toBeNull());
  });

  it('switches to plaintext fallback storage and saves the selection', async () => {
    renderPanel();
    await openSection('provider');

    await fireEvent.click(await screen.findByText('高级设置'));
    const storageSelect = await screen.findByRole('combobox', { name: 'API Key 存储' });
    await fireEvent.change(storageSelect, { target: { value: 'plaintext_fallback' } });

    expect(screen.getByTestId('plaintext-api-key-warning')).toHaveTextContent('写入本机 Aura 配置');

    await fireEvent.click(screen.getByRole('button', { name: /保存设置/ }));

    expect(invokeMock).toHaveBeenCalledWith(
      'save_config',
      expect.objectContaining({
        config: expect.objectContaining({ api_key_storage: 'plaintext_fallback' }),
      }),
    );
  });

  it('rejects bare single-key hotkeys during capture', async () => {
    renderPanel({
      hotkeyConflictMessage: '无法注册 "Alt+Shift+T"：已被占用。',
    });
    await openSection('general');

    const input = await screen.findByDisplayValue('CmdOrCtrl+T');
    await fireEvent.focus(input);
    await fireEvent.keyDown(input, { key: 't' });

    expect(screen.getByTestId('hotkey-input-message')).toHaveTextContent('快捷键至少需要包含一个修饰键');
    expect(screen.getByTestId('hotkey-conflict-inline')).toHaveTextContent('无法注册 "Alt+Shift+T"');
    expect(input).toHaveValue('CmdOrCtrl+T');
  });

  it('captures modifier-based hotkeys and clears the inline validation message', async () => {
    renderPanel();
    await openSection('general');

    const input = await screen.findByDisplayValue('CmdOrCtrl+T');
    await fireEvent.focus(input);
    await fireEvent.keyDown(input, { key: 't' });
    await fireEvent.keyDown(input, { key: 'k', ctrlKey: true });
    expect(await fireEvent.keyDown(input, { key: 'Tab' })).toBe(true);

    expect(screen.queryByTestId('hotkey-input-message')).not.toBeInTheDocument();
    expect(input).toHaveValue('Ctrl+K');
  });

  it.each([
    ['F12', 'F12', 'Ctrl+F12'],
    [' ', 'Space', 'Ctrl+Space'],
    ['?', 'Slash', 'Ctrl+Slash'],
  ])('records a shortcut for %s by physical key', async (key, code, expected) => {
    renderPanel();
    await openSection('general');
    const input = await screen.findByLabelText('快捷键');
    await fireEvent.keyDown(input, { key, code, ctrlKey: true });
    expect(persisted.config.hotkey).toBe(expected);
    expect(input).toHaveValue(expected);
  });

  it.each([
    ['MacIntel', { ctrlKey: true }, 'Ctrl+K'],
    ['MacIntel', { metaKey: true }, 'Cmd+K'],
    ['MacIntel', { ctrlKey: true, metaKey: true }, 'Ctrl+Cmd+K'],
    ['Win32', { ctrlKey: true }, 'Ctrl+K'],
    ['Win32', { ctrlKey: true, metaKey: true, altKey: true, shiftKey: true }, 'Ctrl+Meta+Alt+Shift+K'],
  ] as const)('captures and reloads explicit modifiers on %s with %o', async (platform, modifiers, expected) => {
    const platformMock = vi.spyOn(navigator, 'platform', 'get').mockReturnValue(platform);
    try {
      const first = renderPanel();
      await openSection('general');
      const input = await screen.findByDisplayValue('CmdOrCtrl+T');
      await fireEvent.keyDown(input, { key: 'k', ...modifiers });
      expect(persisted.config.hotkey).toBe(expected);
      expect(input).toHaveValue(expected);
      first.unmount();
      renderPanel();
      await openSection('general');
      expect(await screen.findByLabelText('快捷键')).toHaveValue(expected);
    } finally {
      platformMock.mockRestore();
    }
  });

  it('shows a startup hotkey conflict on first open and retries the saved alias without a settings write', async () => {
    persisted.hotkey_registered = false;
    overrideCommand('retry_saved_hotkey', async () => {
      persisted = { ...persisted, hotkey_registered: true };
      return persisted;
    });
    renderPanel();
    expect(await screen.findByText(/CmdOrCtrl\+T.*已保存但未注册/)).toBeVisible();
    await openSection('provider');
    await fireEvent.input(await screen.findByLabelText('模型', { exact: true }), { target: { value: 'draft-model' } });
    await openSection('general');
    expect(screen.getByLabelText('快捷键')).toHaveValue('CmdOrCtrl+T');
    await fireEvent.click(screen.getByRole('button', { name: '重试注册' }));
    expect(invokeMock).toHaveBeenCalledWith('retry_saved_hotkey', { hotkey: 'CmdOrCtrl+T' });
    expect(screen.queryByText(/已保存但未注册/)).toBeNull();
    expect(invokeMock).not.toHaveBeenCalledWith('save_config', expect.anything());
    await openSection('provider');
    expect(screen.getByLabelText('模型', { exact: true })).toHaveValue('draft-model');
  });

  it('retries a startup hotkey conflict by recapturing the same keys only while unregistered', async () => {
    persisted = { ...snapshot({ ...baseConfig, hotkey: 'Ctrl+K' }), hotkey_registered: false };
    const retry = vi.fn()
      .mockRejectedValueOnce('Hotkey save rejected: occupied')
      .mockImplementation(async () => {
        persisted = { ...persisted, hotkey_registered: true };
        return persisted;
      });
    overrideCommand('retry_saved_hotkey', retry);
    renderPanel();
    await openSection('general');
    const input = await screen.findByDisplayValue('Ctrl+K');
    const record = () => fireEvent.keyDown(input, { key: 'k', ctrlKey: true });
    await record();
    expect(retry).toHaveBeenCalledWith({ hotkey: 'Ctrl+K' });
    expect(screen.getByText(/已保存但未注册/)).toBeVisible();
    await record();
    expect(screen.queryByText(/已保存但未注册/)).toBeNull();
    await record();
    expect(retry).toHaveBeenCalledTimes(2);
    expect(invokeMock).not.toHaveBeenCalledWith('save_config', expect.anything());
  });

  it('keeps the startup hotkey conflict across unrelated saves without attempting registration', async () => {
    persisted.hotkey_registered = false;
    renderPanel();
    await openSection('general');
    await fireEvent.click(screen.getByRole('switch', { name: '普通翻译窗口置顶' }));
    expect(persisted.config.window_pinned).toBe(true);
    expect(screen.getByText(/已保存但未注册/)).toBeVisible();
    expect(invokeMock).not.toHaveBeenCalledWith('retry_saved_hotkey', expect.anything());
  });

  it('saves the clipboard trigger directly without enabling selection', async () => {
    renderPanel();
    await openSection('general');

    const auraSwitch = await screen.findByRole('switch', { name: /复制后翻译/ });
    expect(auraSwitch).toHaveAttribute('aria-checked', 'false');

    await fireEvent.click(auraSwitch);
    expect(persisted.config.desktop.selection).toBe('off');
    expect(screen.queryByRole('button', { name: '保存设置' })).toBeNull();

    expect(invokeMock).toHaveBeenCalledWith(
      'save_config',
      expect.objectContaining({
        config: expect.objectContaining({ aura_mode_enabled: true }),
      }),
    );
  });

  it('disables desktop-only controls and offers the editor on Wayland', async () => {
    persisted = snapshot({ ...baseConfig, aura_mode_enabled: true });
    systemCapabilities = waylandCapabilities;

    renderPanel();
    await openSection('general');

    const auraSwitch = await screen.findByRole('switch', { name: /复制后翻译/ });
    expect(auraSwitch).toHaveAttribute('aria-checked', 'false');
    expect(auraSwitch).toBeDisabled();
    expect(screen.getByTestId('aura-mode-platform-note')).toHaveTextContent('不支持');
    expect(screen.getByLabelText('快捷键', { exact: true })).toBeDisabled();
    await fireEvent.click(screen.getByRole('button', { name: '打开翻译' }));
    expect(invokeMock).toHaveBeenCalledWith('open_translation_editor');

    await fireEvent.click(auraSwitch);
    await fireEvent.click(screen.getByRole('button',{name:'普通模式'}));
    expect(persisted.config.desktop.mode).toBe('normal');

    expect(invokeMock).toHaveBeenCalledWith(
      'save_config',
      expect.objectContaining({
        config: expect.objectContaining({ aura_mode_enabled: false }),
      }),
    );
  });

  it('loads and saves the sensitive clipboard guard preference', async () => {
    renderPanel();
    await openSection('privacy');

    const guardSwitch = await screen.findByRole('switch', { name: /跳过疑似密码和密钥/ });
    expect(guardSwitch).toHaveAttribute('aria-checked', 'true');

    await fireEvent.click(guardSwitch);

    expect(invokeMock).toHaveBeenCalledWith(
      'save_config',
      expect.objectContaining({
        config: expect.objectContaining({ aura_guard_enabled: false }),
      }),
    );
  });

  it('loads and saves the window pin preference', async () => {
    const onsaved = vi.fn();

    renderPanel({ onsaved });
    await openSection('general');

    const pinSwitch = await screen.findByRole('switch', { name: '普通翻译窗口置顶' });
    expect(pinSwitch).toHaveAttribute('aria-checked', 'false');

    await fireEvent.click(pinSwitch);

    expect(invokeMock).toHaveBeenCalledWith(
      'save_config',
      expect.objectContaining({
        config: expect.objectContaining({ window_pinned: true }),
      }),
    );
    await waitFor(() => {
      expect(onsaved).toHaveBeenCalledWith(expect.objectContaining({ window_pinned: true }));
    });
  });

  it('opens connection settings for an unconfigured build without a guest service', async () => {
    persisted = snapshot({ ...baseConfig, api_key: '', setup_completed: false }, baseProfileStore, needsSetupStatus);

    renderPanel();

    expect(await screen.findByRole('heading', { name: '云端 API配置' })).toBeInTheDocument();
    expect(screen.getByTestId('settings-nav-provider')).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByLabelText('API Key', { exact: true })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '返回在线试译' })).not.toBeInTheDocument();
    expect(screen.getByTestId('probe-provider-button')).toBeDisabled();
    expect(screen.getByTestId('onboarding-trial-button')).toBeDisabled();
  });

  it.each([
    ['Wayland', waylandCapabilities],
    ['a desktop with global shortcuts', desktopCapabilities],
  ])('lets an unconfigured user return to guest trial on %s', async (_platform, capabilities) => {
    persisted = snapshot({ ...baseConfig, api_key: '', setup_completed: false }, baseProfileStore, needsSetupStatus);
    systemCapabilities = capabilities;
    guestTrialAvailable = true;

    renderPanel();
    const guestEntry = await screen.findByRole('button', { name: '返回在线试译' });
    expect(guestEntry).toBeEnabled();
    expect(guestEntry.closest('[data-tauri-drag-region]')).toBeNull();
    await fireEvent.click(guestEntry);
    expect(invokeMock).toHaveBeenCalledWith('open_translation_editor');
    expect(invokeMock).not.toHaveBeenCalledWith('save_config', expect.anything());
  });

  it.each([
    { localOnly: true, guestAvailable: true },
    { localOnly: false, guestAvailable: false },
  ])('routes the pending overview to service settings with localOnly=$localOnly', async ({ localOnly, guestAvailable }) => {
    persisted = snapshot({
      ...baseConfig,
      desktop: { ...defaultDesktop(), local_only: localOnly },
      api_key: '',
      setup_completed: false,
    }, baseProfileStore, needsSetupStatus);
    guestTrialAvailable = guestAvailable;
    renderPanel();
    await fireEvent.input(await screen.findByLabelText('API Key'), { target: { value: 'synthetic-draft' } });
    await openSection('overview');
    expect(screen.getByText('待配置')).toBeVisible();
    expect(screen.queryByRole('button', { name: /在线试译/ })).toBeNull();

    const entry = screen.getByRole('button', { name: /^(打开|配置)翻译/ });
    const label = entry.textContent?.trim();
    await fireEvent.click(entry);
    expect(invokeMock.mock.calls.map(([name]) => name)).not.toContain('open_translation_editor');
    expect(label).toBe('配置翻译服务');
    expect(screen.getByRole('heading', { name: '服务连接' })).toBeVisible();
    expect(screen.getByLabelText('API Key')).toHaveValue('synthetic-draft');
    expect(invokeMock).not.toHaveBeenCalledWith('save_config', expect.anything());
  });

  it('keeps the overview editor and guest entries in sync with service readiness', async () => {
    guestTrialAvailable = true;
    renderPanel();
    const overview = await screen.findByTestId('dashboard-overview');
    expect(within(overview).getByRole('status')).toHaveTextContent('已关闭');
    await fireEvent.click(screen.getByRole('button', { name: '打开翻译' }));
    expect(invokeMock).toHaveBeenCalledWith('open_translation_editor');
    invokeMock.mockClear();

    setPersisted(snapshot({ ...baseConfig, api_key: '' }, baseProfileStore, needsSetupStatus, 2));
    await fireEvent.click(await screen.findByRole('button', { name: '返回在线试译' }));
    expect(invokeMock).toHaveBeenCalledWith('open_translation_editor');
    expect(invokeMock).not.toHaveBeenCalledWith('guest_trial_translate', expect.anything());
  });

  it('uses the active local-only policy when a different profile has an unsaved draft', async () => {
    guestTrialAvailable = true;
    renderPanel();
    await openSection('provider');
    await fireEvent.input(await screen.findByLabelText('模型'), { target: { value: 'draft-model' } });
    await openSection('overview');

    const local = { ...alternateConfig, api_key: '', desktop: { ...defaultDesktop(), local_only: true } };
    setPersisted({ ...withBothProfiles(local, 2), runtime_status: needsSetupStatus });
    await fireEvent.click(await screen.findByRole('button', { name: '配置翻译服务' }));
    expect(screen.getByLabelText('模型')).toHaveValue('draft-model');
    expect(screen.queryByRole('button', { name: /在线试译/ })).toBeNull();
    expect(invokeMock).not.toHaveBeenCalledWith('open_translation_editor');
  });

  it('runs a provider test using the current unsaved settings', async () => {
    renderPanel();
    await openSection('provider');

    await fireEvent.input(await screen.findByPlaceholderText('sk-...'), {
      target: { value: 'sk-updated' },
    });
    await fireEvent.click(screen.getByTestId('probe-provider-button'));

    expect(invokeMock).toHaveBeenCalledWith(
      'probe_provider',
      expect.objectContaining({
        config: expect.objectContaining({ api_key: 'sk-updated' }),
      }),
    );
    expect(invokeMock).not.toHaveBeenCalledWith('save_config', expect.anything());
    expect(await screen.findByTestId('provider-probe-message')).toHaveTextContent('服务商测试成功');
  });

  it('does not reuse a stored key when switching providers', async () => {
    renderPanel();
    await openSection('provider');

    const providerSelect = await screen.findByRole('combobox', { name: '服务商' });
    await fireEvent.change(providerSelect, { target: { value: 'openrouter' } });

    expect(invokeMock).not.toHaveBeenCalledWith('load_provider_api_key',expect.anything());
    expect(screen.getByLabelText('API Key')).toHaveValue('');
  });

  it('blocks saving the same fixed language and allows automatic detection', async () => {
    renderPanel();
    await openSection('profiles');
    const source = await screen.findByLabelText('原文语言');
    await fireEvent.input(screen.getByPlaceholderText('配置方案名称'), { target: { value: '新方案' } });
    await fireEvent.change(source, { target: { value: 'Chinese' } });
    const save = screen.getByRole('button', { name: '保存设置' });
    const create = screen.getByRole('button', { name: '另存为新方案' });
    expect(save).toBeDisabled();
    expect(create).toBeDisabled();
    expect(screen.getByText(/原文语言.*首选语言.*不同/)).toBeInTheDocument();
    await fireEvent.click(save);
    expect(invokeMock).not.toHaveBeenCalledWith('save_config', expect.anything());

    await fireEvent.change(source, { target: { value: 'auto' } });
    expect(create).toBeEnabled();
    expect(screen.queryByText(/原文语言.*首选语言.*不同/)).toBeNull();
  });

  it('lets users repair the same fixed language in an existing profile', async () => {
    persisted = snapshot({ ...baseConfig, source_lang: 'Chinese' }, baseProfileStore, needsSetupStatus);
    renderPanel();
    await openSection('profiles');
    const source = await screen.findByLabelText('原文语言');
    expect(source).toHaveValue('Chinese');
    expect(screen.queryByText(/原文语言.*首选语言.*不同/)).toBeInTheDocument();
    const save = screen.getByRole('button', { name: '保存设置' });
    expect(save).toBeDisabled();
    await fireEvent.change(source, { target: { value: 'English' } });
    await fireEvent.click(save);
    await waitFor(() => expect(persisted.config).toMatchObject({ source_lang: 'English', target_lang: 'Chinese' }));
  });

  it('waits for provider defaults before creating a translation profile', async () => {
    const defaults = deferred<{ base_url: string; models: string[] }>();
    overrideCommand('get_provider_defaults', () => defaults.promise);
    persisted = withBothProfiles(baseConfig, 1);
    renderPanel();

    await openSection('provider');
    await fireEvent.click(await screen.findByRole('button',{name:'本地推理'}));
    await openSection('profiles');
    await fireEvent.input(screen.getByPlaceholderText('配置方案名称'), { target: { value: 'Local provider' } });

    const create = screen.getByRole('button', { name: '另存为新方案' });
    expect(create).toBeDisabled();
    expect(screen.getByRole('button', { name: '启用' })).toBeEnabled();
    await fireEvent.click(create);
    expect(invokeMock).not.toHaveBeenCalledWith('create_translation_profile', expect.anything());

    defaults.resolve({ base_url: 'http://localhost:11434/v1', models: ['qwen2.5'] });
    await waitFor(() => expect(create).toBeEnabled());
    await fireEvent.click(create);
    expect(invokeMock).toHaveBeenCalledWith('create_translation_profile', expect.objectContaining({
      name: 'Local provider',
      config: expect.objectContaining({ provider: 'ollama', model: 'qwen2.5', api_base_url: 'http://localhost:11434/v1' }),
    }));
  });

  it('creates and renames a profile after immediate global updates without undoing them', async () => {
    overrideCommand('create_translation_profile', (payload) => {
      const profile = {
        ...baseProfileStore.profiles[0],
        id: 'focus-jp',
        name: payload?.name ?? 'Focus JP',
        model: payload?.config?.model ?? baseConfig.model,
      };
      const profiles = { active_profile_id: profile.id, profiles: [profile, ...baseProfileStore.profiles] };
      setPersisted(snapshot({ ...persisted.config, active_profile_id: profile.id, model: profile.model }, profiles, readyStatus, persisted.revision + 1));
      return Promise.resolve(persisted);
    });
    overrideCommand('rename_translation_profile', (payload) => {
      const profiles = {
        ...persisted.profiles,
        profiles: persisted.profiles.profiles.map((profile) =>
          profile.id === payload?.profileId ? { ...profile, name: payload.name ?? 'Renamed' } : profile,
        ),
      };
      setPersisted({ ...persisted, profiles });
      return Promise.resolve(profiles);
    });

    renderPanel();
    await openSection('general');
    const shortcut = await screen.findByLabelText('快捷键', { exact: true });
    await fireEvent.keyDown(shortcut, { key: 'y', ctrlKey: true });
    await openSection('system');
    await fireEvent.click(screen.getByRole('switch', { name: '后台翻译通知' }));
    await openSection('provider');
    await fireEvent.input(await screen.findByLabelText('模型', { exact: true }), { target: { value: 'focus-model' } });
    await openSection('profiles');

    await fireEvent.input(await screen.findByPlaceholderText('配置方案名称'), {
      target: { value: 'Focus JP' },
    });
    await fireEvent.click(screen.getByRole('button', { name: /另存为新方案/ }));
    expect(invokeMock).toHaveBeenCalledWith(
      'create_translation_profile',
      expect.objectContaining({
        name: 'Focus JP',
        expectedRevision: 3,
        config: expect.objectContaining({
          active_profile_id: 'default', model: 'focus-model', hotkey: 'Ctrl+Y', notifications_enabled: false,
        }),
      }),
    );

    await waitFor(() => expect(screen.getByPlaceholderText('配置方案名称')).toHaveValue('Focus JP'));
    expect(persisted.config).toMatchObject({
      active_profile_id: 'focus-jp', model: 'focus-model', hotkey: 'Ctrl+Y', notifications_enabled: false,
    });
    expect(screen.queryByText('有未保存的更改')).toBeNull();
    expect(screen.queryByTestId('settings-profile-conflict')).not.toBeInTheDocument();
    await openSection('general');
    expect(screen.getByLabelText('快捷键', { exact: true })).toHaveValue('Ctrl+Y');
    await openSection('system');
    expect(screen.getByRole('switch', { name: '后台翻译通知' })).not.toBeChecked();

    await openSection('profiles');
    await fireEvent.input(screen.getByPlaceholderText('配置方案名称'), {
      target: { value: 'Renamed' },
    });
    await fireEvent.click(screen.getByRole('button', { name: /重命名当前方案/ }));
    expect(invokeMock).toHaveBeenCalledWith('rename_translation_profile', {
      profileId: 'focus-jp',
      name: 'Renamed',
    });
  });

  it('retains a committed shortcut when another profile becomes active after creation', async () => {
    persisted = withBothProfiles(baseConfig, 1);
    overrideCommand('create_translation_profile', () => {
      const profile = { ...baseProfileStore.profiles[0], id: 'new-profile', name: '新方案' };
      const profiles = [...persisted.profiles.profiles, profile];
      const created = snapshot({ ...persisted.config, active_profile_id: profile.id }, {
        active_profile_id: profile.id, profiles,
      }, readyStatus, 3);
      setPersisted(created);
      setPersisted(snapshot({ ...alternateConfig, hotkey: created.config.hotkey }, {
        active_profile_id: alternateConfig.active_profile_id, profiles,
      }, readyStatus, 4));
      return Promise.resolve(created);
    });

    renderPanel();
    await openSection('general');
    await fireEvent.keyDown(await screen.findByLabelText('快捷键', { exact: true }), { key: 'y', ctrlKey: true });
    await openSection('profiles');
    await fireEvent.input(await screen.findByPlaceholderText('配置方案名称'), { target: { value: '新方案' } });
    await fireEvent.click(screen.getByRole('button', { name: '另存为新方案' }));
    await waitFor(() => expect(screen.getByPlaceholderText('配置方案名称')).toHaveValue('第二方案'));
    expect(screen.queryByTestId('settings-profile-conflict')).toBeNull();
    await openSection('general');
    expect(screen.getByLabelText('快捷键', { exact: true })).toHaveValue('Ctrl+Y');
  });

  it('binds current history replay to the service shown at confirmation', async () => {
    renderPanel();
    await openSection('history');
    await fireEvent.click(await screen.findByTestId('history-toggle-history-1'));
    await fireEvent.click(screen.getByText('当前方案重译'));
    expect(invokeMock).toHaveBeenCalledWith('replay_translation_history_entry', {
      entryId: 'history-1', retryWithOriginal: false,
      approvedCurrent: {
        active_profile_id: baseConfig.active_profile_id, provider: baseConfig.provider,
        api_base_url: baseConfig.api_base_url, model: baseConfig.model,
      },
    });
  });

  it('retries, copies, deletes, and clears history entries from the history section', async () => {
    const firstView = renderPanel();
    await openSection('history');

    expect(await screen.findByTestId('history-list')).toHaveTextContent('Hello world');

    await fireEvent.click(screen.getByTestId('history-toggle-history-1'));
    await fireEvent.click(screen.getByTestId('history-retry-history-1'));
    expect(invokeMock).toHaveBeenCalledWith('replay_translation_history_entry', {
      entryId: 'history-1',
      retryWithOriginal: true,
      approvedCurrent: {
        active_profile_id: baseConfig.active_profile_id, provider: baseConfig.provider,
        api_base_url: baseConfig.api_base_url, model: baseConfig.model,
      },
    });

    await fireEvent.click(screen.getByTestId('history-copy-history-1'));
    expect(invokeMock).toHaveBeenCalledWith('copy_translation_history_entry', {
      entryId: 'history-1',
    });

    await fireEvent.click(screen.getByTestId('history-delete-history-1'));
    await fireEvent.click(screen.getByTestId('confirm-delete-history-1'));
    expect(invokeMock).toHaveBeenCalledWith('delete_translation_history_entry', {
      entryId: 'history-1',
    });

    firstView.unmount();

    renderPanel();
    await openSection('history');

    await fireEvent.click(await screen.findByTestId('clear-all-button'));
    expect(invokeMock).not.toHaveBeenCalledWith('clear_translation_history');

    await fireEvent.click(screen.getByTestId('clear-confirm-commit'));
    expect(invokeMock).toHaveBeenCalledWith('clear_translation_history');
  });

  it('shows a history-only load error and lets the user retry without leaving settings', async () => {
    const history = deferred<typeof baseHistoryEntries>();
    overrideCommand('get_translation_history', () => history.promise);
    renderPanel();
    await openSection('general');
    expect(await screen.findByRole('heading', { name: '触发方式' })).toBeInTheDocument();


    await openSection('history');
    expect(await screen.findByText('正在加载翻译历史…')).toHaveAttribute('role', 'status');
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('get_translation_history'));
    expect(screen.queryByTestId('history-empty')).not.toBeInTheDocument();
    history.reject(new Error('history command unavailable'));
    expect(await screen.findByText('无法加载翻译历史。')).toHaveAttribute('role', 'alert');

    await openSection('general');
    expect(await screen.findByRole('heading', { name: '触发方式' })).toBeInTheDocument();
    expect(screen.queryByText('无法加载翻译历史。')).not.toBeInTheDocument();
    await openSection('history');
    const retry = await screen.findByRole('button', { name: '重新加载历史' });
    overrideCommand('get_translation_history', () => Promise.resolve(baseHistoryEntries));
    await fireEvent.click(retry);
    expect(await screen.findByTestId('history-list')).toHaveTextContent('Hello world');
    expect(screen.queryByText('无法加载翻译历史。')).not.toBeInTheDocument();
  });

  it('refreshes on history changes and on re-entry while keeping an open record and search during live updates', async () => {
    let entries = baseHistoryEntries;
    overrideCommand('get_translation_history', () => Promise.resolve(entries));
    renderPanel();
    await openSection('history');
    const list = await screen.findByTestId('history-list');
    await fireEvent.click(screen.getByTestId('history-toggle-history-1'));
    await fireEvent.input(screen.getByTestId('history-search'), { target: { value: 'world' } });

    const [original] = baseHistoryEntries;
    const second = { ...original, id: 'history-2', source_text: 'Welcome to the world', created_at_ms: original.created_at_ms + 1 };
    const pendingHistory = deferred<typeof entries>();
    overrideCommand('get_translation_history', () => pendingHistory.promise);
    historyChanged?.();
    expect(screen.getByTestId('history-details-history-1')).toBeVisible();
    pendingHistory.resolve([second, original]);
    await waitFor(() => expect(within(list).getAllByRole('article')[0]).toHaveTextContent(second.source_text));
    expect(screen.getByTestId('history-details-history-1')).toBeVisible();
    expect(screen.getByTestId('history-search')).toHaveValue('world');

    await openSection('general');
    expect(historyChanged).toBeUndefined();
    const third = { ...second, id: 'history-3', source_text: 'History while elsewhere', created_at_ms: second.created_at_ms + 1 };
    entries = [third, second, original];
    overrideCommand('get_translation_history', () => Promise.resolve(entries));
    await openSection('history');
    expect(await screen.findByText(third.source_text)).toBeInTheDocument();
    const reopenedList = await screen.findByTestId('history-list');
    expect(within(reopenedList).getAllByRole('article')[0]).toHaveTextContent(third.source_text);
  });

  it.each([
    { action: 'delete', command: 'delete_translation_history_entry' },
    { action: 'clear', command: 'clear_translation_history' },
  ])('ignores a stale history read after $action and refreshes changes received during the mutation', async ({ action, command }) => {
    renderPanel();
    await openSection('history');
    expect(await screen.findByTestId('history-list')).toBeInTheDocument();

    const staleRead = deferred<typeof baseHistoryEntries>();
    const mutation = deferred<typeof baseHistoryEntries>();
    overrideCommand('get_translation_history', () => staleRead.promise);
    overrideCommand(command, () => mutation.promise);
    historyChanged?.();

    if (action === 'delete') {
      await fireEvent.click(screen.getByTestId('history-delete-history-1'));
    await fireEvent.click(screen.getByTestId('confirm-delete-history-1'));
    } else {
      await fireEvent.click(screen.getByTestId('clear-all-button'));
      await fireEvent.click(screen.getByTestId('clear-confirm-commit'));
    }
    await waitFor(() => expect(invokeMock.mock.calls.some(([name]) => name === command)).toBe(true));

    const latest = { ...baseHistoryEntries[0], id: 'history-2', source_text: 'Finished during the mutation' };
    const readLatest = vi.fn(() => Promise.resolve([latest]));
    overrideCommand('get_translation_history', readLatest);
    historyChanged?.();
    expect(readLatest).not.toHaveBeenCalled();
    mutation.resolve([]);
    expect(await screen.findByText(latest.source_text)).toBeInTheDocument();
    expect(readLatest).toHaveBeenCalledOnce();

    if (action === 'delete') staleRead.resolve(baseHistoryEntries);
    else staleRead.reject(new Error('the stale request failed'));
    await staleRead.promise.catch(() => {});
    await tick();
    expect(screen.queryByText('Hello world')).not.toBeInTheDocument();
    expect(screen.queryByText('无法加载翻译历史。')).not.toBeInTheDocument();
    expect(screen.getByTestId('history-list')).toHaveTextContent(latest.source_text);
  });

  it('reads current history after a failed deletion invalidates a refresh', async () => {
    renderPanel();
    await openSection('history');
    expect(await screen.findByTestId('history-list')).toBeInTheDocument();

    const supersededRead = deferred<typeof baseHistoryEntries>();
    const deletion = deferred<typeof baseHistoryEntries>();
    overrideCommand('get_translation_history', () => supersededRead.promise);
    overrideCommand('delete_translation_history_entry', () => deletion.promise);
    historyChanged?.();
    await fireEvent.click(screen.getByTestId('history-delete-history-1'));
    await fireEvent.click(screen.getByTestId('confirm-delete-history-1'));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('delete_translation_history_entry', { entryId: 'history-1' }));

    const latest = { ...baseHistoryEntries[0], id: 'history-2', source_text: 'Finished before the deletion failed' };
    overrideCommand('get_translation_history', () => Promise.resolve([latest, ...baseHistoryEntries]));
    deletion.reject(new Error('history file unavailable'));
    expect(await screen.findByText(latest.source_text)).toBeInTheDocument();
    expect(screen.getByText('无法删除选中的历史记录。')).toHaveAttribute('role', 'alert');
    supersededRead.resolve(baseHistoryEntries);
    await supersededRead.promise;
    await tick();
    expect(screen.getByText(latest.source_text)).toBeInTheDocument();
  });
  it('saves and tests the same normalized provider settings before opening the first translation', async () => {
    let trialCalls = 0;
    persisted = snapshot({ ...baseConfig, target_lang: 'Arabic', setup_completed: false });
    overrideCommand('trial_translate', () => {
      trialCalls += 1;
      setPersisted({ ...persisted, config: { ...persisted.config, setup_completed: true } }, false);
      return Promise.resolve({
        ok: true,
        message: '试译成功。',
        translated_text: 'مرحبًا بالعالم!',
        config_changed: false,
      });
    });

    renderPanel();

    const trialButton = await screen.findByTestId('onboarding-trial-button');
    await fireEvent.input(screen.getByLabelText('模型', { exact: true }), {
      target: { value: ' custom-model:7b ' },
    });
    await fireEvent.input(screen.getByLabelText('API 地址', { exact: true }), {
      target: { value: 'http://127.0.0.1:8888/custom/v1' },
    });
    await fireEvent.input(screen.getByLabelText('API Key', { exact: true }), {
      target: { value: '  sk-trial  ' },
    });
    expect(trialButton).not.toBeDisabled();
    await fireEvent.click(trialButton);

    const feedback = await screen.findByTestId('onboarding-success');
    expect(screen.queryByText('مرحبًا بالعالم!')).not.toBeInTheDocument();
    expect(feedback).not.toHaveAttribute('lang');
    expect(within(feedback).getByText('示例试译成功')).not.toHaveAttribute('lang');
    expect(trialCalls).toBe(1);
    // Settings are persisted first so the trial exercises exactly what the hotkey will use.
    expect(invokeMock).toHaveBeenCalledWith('save_config', {
      expectedRevision: 1,
      config: expect.objectContaining({
        model: 'custom-model:7b',
        api_base_url: 'http://127.0.0.1:8888/custom/v1',
        api_key: 'sk-trial',
      }),
    });
    expect(invokeMock).toHaveBeenCalledWith(
      'trial_translate',
      {
        config: expect.objectContaining({
          model: 'custom-model:7b',
          api_base_url: 'http://127.0.0.1:8888/custom/v1',
          api_key: 'sk-trial',
          provider: 'deepseek',
          target_lang: 'Arabic',
        }),
      },
    );
    expect(invokeMock).not.toHaveBeenCalledWith('complete_setup');
    expect(screen.queryByTestId('onboarding-trial-button')).not.toBeInTheDocument();
    const continueButton = screen.getByRole('button', { name: '开始翻译' });
    await waitFor(() => expect(continueButton).toHaveFocus());
    await fireEvent.click(continueButton);
    expect(invokeMock).toHaveBeenCalledWith('open_translation_editor');
  });

  it('keeps setup incomplete when the trial translation fails', async () => {
    persisted = snapshot({ ...baseConfig, setup_completed: false });
    overrideCommand('trial_translate', () => Promise.resolve({
      ok: false,
      message: 'API error (401): invalid key',
      translated_text: null,
      config_changed: false,
    }));

    renderPanel();
    await fireEvent.click(await screen.findByTestId('onboarding-trial-button'));

    expect(invokeMock).not.toHaveBeenCalledWith('complete_setup');
    const failure = await screen.findByTestId('onboarding-trial-message');
    expect(within(failure).getByText(/认证失败/)).not.toHaveAttribute('lang');
    expect(screen.getByLabelText('API Key', { exact: true })).toBeInTheDocument();
    expect(screen.getByTestId('onboarding-trial-button')).toBeEnabled();
    expect(screen.queryByTestId('onboarding-success')).toBeNull();
  });

  it('reloads the current profile and readiness when a trial belongs to the previous profile', async () => {
    const switchedConfig = {
      ...baseConfig,
      setup_completed: false,
      active_profile_id: 'external',
      model: 'external-model',
      api_base_url: 'http://127.0.0.1:8001/v1',
      api_key: '',
    };
    const switchedProfileStore = {
      active_profile_id: switchedConfig.active_profile_id,
      profiles: [
        ...baseProfileStore.profiles,
        { ...baseProfileStore.profiles[0], id: 'external', name: '外部方案' },
      ],
    };
    const changedResult = {
      ok: false,
      message: '试译配置已更改。',
      translated_text: null,
      config_changed: true,
    };
    let finishTrial!: (value: typeof changedResult) => void;
    const pendingTrial = new Promise<typeof changedResult>((resolve) => { finishTrial = resolve; });
    const onsaved = vi.fn();

    persisted = snapshot({ ...baseConfig, setup_completed: false });
    systemCapabilities = waylandCapabilities;
    overrideCommand('trial_translate', () => pendingTrial);

    renderPanel({ onsaved });
    const trialButton = await screen.findByTestId('onboarding-trial-button');
    expect(screen.getByRole('button', { name: '打开翻译' })).toBeInTheDocument();
    await fireEvent.click(trialButton);
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('trial_translate', {
      config: expect.objectContaining({ active_profile_id: 'default' }),
    }));
    expect(screen.getByTestId('settings-nav-profiles')).toBeDisabled();
    expect(screen.getByLabelText('模型', { exact: true })).toBeDisabled();

    setPersisted(snapshot(switchedConfig, switchedProfileStore, needsSetupStatus, 3));
    finishTrial(changedResult);

    const stale = await screen.findByTestId('onboarding-trial-message');
    expect(within(stale).getByText('当前配置已切换，请用新配置重新试译。')).not.toHaveAttribute('lang');
    expect(screen.getByLabelText('模型', { exact: true })).toHaveValue(switchedConfig.model);
    expect(screen.getByLabelText('API 地址', { exact: true })).toHaveValue(switchedConfig.api_base_url);
    expect(screen.getByLabelText('API Key', { exact: true })).toHaveValue('');
    expect(screen.queryByRole('button', { name: '打开翻译' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '开始翻译' })).not.toBeInTheDocument();
    expect(screen.queryByTestId('onboarding-success')).not.toBeInTheDocument();
    expect(screen.queryByText('有未保存的更改')).not.toBeInTheDocument();
    expect(onsaved).not.toHaveBeenCalled();
    expect(invokeMock).not.toHaveBeenCalledWith('complete_setup');

    await openSection('profiles');
    expect(screen.getByTestId('profile-list')).toHaveTextContent('外部方案');
  });

  it('synchronizes a clean draft to the active profile without leaving the open section', async () => {
    persisted = withBothProfiles(baseConfig, 1);
    renderPanel();
    await openSection('provider');
    const model = await screen.findByLabelText('模型', { exact: true });
    expect(model).toHaveValue(baseConfig.model);

    setPersisted(withBothProfiles(alternateConfig, 2));

    await waitFor(() => expect(model).toHaveValue(alternateConfig.model));
    expect(screen.getByTestId('settings-nav-provider')).toHaveAttribute('aria-pressed', 'true');
    expect(screen.queryByTestId('settings-profile-conflict')).not.toBeInTheDocument();
    expect(screen.getByLabelText('API 地址', { exact: true })).toHaveValue(alternateConfig.api_base_url);
  });

  it('keeps a dirty profile across an external switch, suppresses the old probe, and lets the user switch back or discard', async () => {
    persisted = withBothProfiles({ ...baseConfig, setup_completed: false }, 1);
    const alternate = { ...alternateConfig, setup_completed: false };
    const pendingProbe = deferred<{ ok: boolean; message: string }>();
    overrideCommand('probe_provider', () => pendingProbe.promise);
    overrideCommand('activate_translation_profile', ({ profileId } = {}) => {
      expect(profileId).toBe('default');
      setPersisted(withBothProfiles({ ...baseConfig, setup_completed: false }, 3));
      return Promise.resolve(persisted.profiles);
    });
    renderPanel();
    await fireEvent.input(await screen.findByLabelText('模型', { exact: true }), { target: { value: 'my-draft' } });
    await fireEvent.click(screen.getByTestId('probe-provider-button'));
    const pendingRefresh = deferred<FixtureSnapshot>();
    overrideCommand('get_settings_snapshot', () => pendingRefresh.promise);
    setPersisted(withBothProfiles(alternate, 2));
    pendingProbe.resolve({ ok: true, message: '过时的连接结果' });

    await waitFor(() => expect(screen.getByTestId('probe-provider-button')).toHaveTextContent('测试连接'));
    expect(screen.queryByText('过时的连接结果')).not.toBeInTheDocument();
    pendingRefresh.resolve(persisted);
    overrideCommand('get_settings_snapshot', () => Promise.resolve(persisted));

    const conflict = await screen.findByTestId('settings-profile-conflict');
    expect(conflict).toHaveTextContent('当前使用「第二方案」。此处保留「Default」的未保存更改。');
    expect(screen.getByLabelText('模型', { exact: true })).toHaveValue('my-draft');
    expect(screen.getByRole('button', { name: '保存设置' })).toBeDisabled();
    expect(screen.getByTestId('probe-provider-button')).toBeDisabled();
    expect(screen.getByTestId('onboarding-trial-button')).toBeDisabled();
    await openSection('history');
    expect(await screen.findByTestId('history-list')).toBeInTheDocument();
    await openSection('provider');
    await fireEvent.click(screen.getByTestId('settings-resume-draft'));
    await waitFor(() => expect(screen.queryByTestId('settings-profile-conflict')).not.toBeInTheDocument());
    expect(screen.getByLabelText('模型', { exact: true })).toHaveValue('my-draft');
    expect(screen.getByRole('button', { name: '保存设置' })).toBeEnabled();

    setPersisted(withBothProfiles(alternate, 4));
    await fireEvent.click(await screen.findByTestId('settings-load-current'));
    await waitFor(() => expect(screen.getByLabelText('模型', { exact: true })).toHaveValue(alternateConfig.model));
    expect(screen.queryByTestId('settings-profile-conflict')).not.toBeInTheDocument();
    expect(screen.queryByText('有未保存的更改')).not.toBeInTheDocument();
  });

  it('allows pausing and changing global appearance during a profile conflict without publishing that draft', async () => {
    persisted = withBothProfiles(baseConfig, 1);
    renderPanel();
    await openSection('provider');
    await fireEvent.input(await screen.findByLabelText('模型'), { target: { value: 'pending-model' } });
    setPersisted(withBothProfiles({ ...alternateConfig, aura_mode_enabled: true }, 2));
    await screen.findByTestId('settings-profile-conflict');
    await openSection('overview');
    expect(screen.queryByTestId('settings-profile-conflict')).toBeNull();
    await fireEvent.click(screen.getByRole('button', { name: '暂停翻译' }));
    await fireEvent.click(screen.getByText('5 分钟'));
    expect(persisted.config.desktop.paused_until).toBeGreaterThan(Date.now() / 1000);
    await openSection('system');
    await fireEvent.change(screen.getByLabelText('字体'), { target: { value: 'serif' } });
    expect(persisted.config).toMatchObject({
      model: alternateConfig.model, active_profile_id: 'alternate', desktop: { face: 'serif' },
    });
    await openSection('provider');
    expect(screen.getByTestId('settings-profile-conflict')).toBeVisible();
    expect(screen.getByLabelText('模型')).toHaveValue('pending-model');
    expect(screen.getByRole('button', { name: '保存设置' })).toBeDisabled();
  });

  it('preserves draft values when the user activates another profile in Settings', async () => {
    persisted = withBothProfiles(baseConfig, 1);
    overrideCommand('activate_translation_profile', () => {
      setPersisted(withBothProfiles(alternateConfig, 2));
      return Promise.resolve(persisted.profiles);
    });
    renderPanel();
    await openSection('provider');
    await fireEvent.input(await screen.findByLabelText('模型', { exact: true }), { target: { value: 'my-draft' } });
    await openSection('profiles');
    await fireEvent.click(screen.getByRole('button', { name: '启用' }));
    expect(await screen.findByTestId('settings-profile-conflict')).toHaveTextContent('第二方案');
    expect(screen.getByTestId('settings-nav-profiles')).toHaveAttribute('aria-pressed', 'true');
    await openSection('provider');
    expect(screen.getByLabelText('模型', { exact: true })).toHaveValue('my-draft');
  });

  it('merges a concurrent pin update into the draft and preserves edits typed during Save', async () => {
    renderPanel();
    await openSection('provider');
    const model = await screen.findByLabelText('模型', { exact: true });
    await fireEvent.input(model, { target: { value: 'first-edit' } });
    setPersisted(snapshot({ ...baseConfig, window_pinned: true }, baseProfileStore, readyStatus, 2));
    await openSection('general');
    await waitFor(() => expect(screen.getByRole('switch', { name: '普通翻译窗口置顶' })).toBeChecked());
    await openSection('provider');
    expect(screen.queryByTestId('settings-profile-conflict')).not.toBeInTheDocument();
    expect(screen.getByLabelText('模型', { exact: true })).toHaveValue('first-edit');

    const saving = deferred<FixtureSnapshot>();
    overrideCommand('save_config', () => saving.promise);
    await fireEvent.click(screen.getByRole('button', { name: '保存设置' }));
    expect(invokeMock).toHaveBeenCalledWith('save_config', {
      expectedRevision: 2,
      config: expect.objectContaining({ window_pinned: true, model: 'first-edit' }),
    });
    await fireEvent.input(screen.getByLabelText('模型', { exact: true }), { target: { value: 'later-edit' } });
    setPersisted(snapshot({ ...persisted.config, model: 'first-edit' }, baseProfileStore, readyStatus, 3));
    saving.resolve(persisted);

    await waitFor(() => expect(screen.getByRole('button', { name: '保存设置' })).toBeEnabled());
    expect(screen.getByLabelText('模型', { exact: true })).toHaveValue('later-edit');
    expect(screen.getByText('有未保存的更改')).toBeInTheDocument();
  });

  it('refreshes and retains a draft when Save detects a switch before the Settings event', async ({ onTestFinished }) => {
    persisted = withBothProfiles(baseConfig, 1);
    renderPanel();
    await openSection('provider');
    await fireEvent.input(await screen.findByLabelText('模型', { exact: true }), { target: { value: 'my-draft' } });
    setPersisted(withBothProfiles(alternateConfig, 2), false);
    const log = vi.spyOn(console, 'error').mockImplementation(() => {});
    onTestFinished(() => log.mockRestore());
    await fireEvent.click(screen.getByRole('button', { name: '保存设置' }));

    expect(await screen.findByTestId('settings-profile-conflict')).toHaveTextContent('第二方案');
    expect(log.mock.calls).toEqual([['Failed to save config:', { error: 'settings_conflict' }]]);
    expect(screen.getByLabelText('模型', { exact: true })).toHaveValue('my-draft');
    expect(screen.getByRole('button', { name: '保存设置' })).toBeDisabled();
    expect(persisted.config).toBe(alternateConfig);
  });

  it('saves the background notification preference', async () => {
    renderPanel();

    await openSection('system');
    const toggle = await screen.findByTestId('notifications-toggle');
    expect(toggle).toHaveAttribute('aria-checked', 'true');

    await fireEvent.click(toggle);

    expect(invokeMock).toHaveBeenCalledWith(
      'save_config',
      expect.objectContaining({
        config: expect.objectContaining({ notifications_enabled: false }),
      }),
    );
  });

  it('keeps the last saved preference visible and blocks double changes while saving', async () => {
    const pending = deferred<FixtureSnapshot>();
    overrideCommand('save_config', () => pending.promise);
    renderPanel();
    await openSection('system');
    const toggle = await screen.findByTestId('notifications-toggle');
    await fireEvent.click(toggle);
    expect(toggle).toBeChecked();
    expect(toggle).toBeDisabled();
    expect(screen.getByText('正在保存设置…')).toBeInTheDocument();
    pending.reject('write failure');
    expect(await screen.findByRole('alert')).toHaveTextContent('无法保存');
    expect(toggle).toBeChecked();
    expect(toggle).toBeEnabled();
    expect(screen.queryByRole('button', { name: '保存设置' })).toBeNull();
  });

  it('keeps update checks opt-in and saves the preference without starting an installer', async () => {
    systemCapabilities = { ...desktopCapabilities, updater: true };
    overrideCommand('update_status', () => Promise.resolve({ phase: 'idle' }));
    overrideCommand('check_for_update', () => Promise.resolve());
    renderPanel();
    await fireEvent.click(await screen.findByTestId('settings-nav-about'));
    const toggle = await screen.findByRole('switch', { name: '自动检查更新' });
    expect(toggle).not.toBeChecked();
    expect(invokeMock).not.toHaveBeenCalledWith('check_for_update', undefined);
    await fireEvent.click(screen.getByRole('button', { name: '检查更新' }));
    await waitFor(() => expect(invokeMock.mock.calls.some(([key]) => key === 'check_for_update')).toBe(true));
    expect(toggle).not.toBeChecked();
    await fireEvent.click(toggle);
    await waitFor(() => expect(persisted.config.desktop.check_updates).toBe(true));
    await fireEvent.click(toggle);
    await waitFor(() => expect(persisted.config.desktop.check_updates).toBe(false));
    expect(invokeMock.mock.calls.some(([key]) => key === 'install_update')).toBe(false);
  });

  it('installs only the offered version after explicit confirmation and handles cancellation', async () => {
    systemCapabilities = { ...desktopCapabilities, updater: true };
    overrideCommand('update_status', () => Promise.resolve({ phase: 'available', version: '0.4.1' }));
    overrideCommand('install_update', () => Promise.reject('invalid signature'));
    renderPanel();
    await fireEvent.click(await screen.findByTestId('settings-nav-about'));
    await fireEvent.click(await screen.findByRole('button', { name: '下载并安装' }));
    await fireEvent.click(screen.getByRole('button', { name: '取消' }));
    expect(invokeMock.mock.calls.some(([key]) => key === 'install_update')).toBe(false);
    await fireEvent.click(screen.getByRole('button', { name: '下载并安装' }));
    await fireEvent.click(screen.getByRole('button', { name: '确认安装' }));
    expect(invokeMock).toHaveBeenCalledWith('install_update', { version: '0.4.1' });
    expect(await screen.findByText('更新未安装，请重试或查看发布页。')).toBeVisible();
  });

  it('shows update notes as text and cancels just the displayed download', async () => {
    systemCapabilities = { ...desktopCapabilities, updater: true };
    overrideCommand('update_status', () => Promise.resolve({
      phase: 'downloading', version: '1.0.0', transfer: 17, downloaded: 25, total: 100,
      notes: '新版功能 <b>说明</b>',
    }));
    overrideCommand('cancel_update', () => Promise.resolve());
    renderPanel();
    await openSection('about');
    expect(await screen.findByText('新版功能 <b>说明</b>')).toBeVisible();
    expect(screen.getByRole('progressbar')).toHaveAttribute('value', '25');
    await fireEvent.click(screen.getByRole('button', { name: '取消下载' }));
    expect(invokeMock).toHaveBeenCalledWith('cancel_update', { transfer: 17 });
    expect(invokeMock.mock.calls.some(([key]) => key === 'install_update')).toBe(false);
  });

  it('finds localized apps by product or executable name without matching installation folders', async () => {
    overrideCommand('applications', () =>
      Promise.resolve([
        { id: 'd:\\private-folder\\jianyingpro.exe', name: '剪映专业版' },
        { id: 'd:\\git\\git-bash.exe', name: 'Git Bash' },
      ]),
    );
    renderPanel();
    await openSection('apps');
    const search = await screen.findByLabelText('搜索应用');
    for (const value of ['剪映', ' JianyingPro ']) {
      await fireEvent.input(search, { target: { value } });
      expect(await screen.findByRole('switch', { name: '剪映专业版 自动翻译' })).toBeVisible();
      expect(screen.queryByText('Git Bash')).toBeNull();
    }
    await fireEvent.input(search, { target: { value: 'private-folder' } });
    expect(screen.getByText('没有匹配的应用')).toBeVisible();
  });

  it('saves app exceptions immediately without committing unrelated edits and removes a reset exception', async () => {
    persisted = snapshot({ ...baseConfig, desktop: { ...defaultDesktop(), selection: 'instant' } });
    overrideCommand('applications', () =>
      Promise.resolve([
        { id: 'one', name: '编辑器' },
        { id: 'two', name: '阅读器' },
      ]),
    );
    renderPanel();
    await openSection('provider');
    await fireEvent.input(await screen.findByLabelText('模型'), { target: { value: 'pending' } });
    await openSection('apps');
    await fireEvent.click(await screen.findByRole('switch', { name: '编辑器 自动翻译' }));
    await waitFor(() => expect(persisted.config.desktop.rules.one.enabled).toBe(false));
    expect(persisted.config.model).toBe(baseConfig.model);
    await fireEvent.click(screen.getByRole('button', { name: '已关闭' }));
    expect(screen.queryByText('阅读器')).toBeNull();
    await fireEvent.click(screen.getByRole('switch', { name: '编辑器 自动翻译' }));
    await waitFor(() => expect(persisted.config.desktop.rules.one).toBeUndefined());
    await fireEvent.click(screen.getByRole('button', { name: '全部' }));
    await fireEvent.click(screen.getByRole('button', { name: '设置 编辑器' }));
    await fireEvent.change(screen.getByLabelText('应用划词方式'), { target: { value: 'icon' } });
    await waitFor(() => expect(persisted.config.desktop.rules.one.trigger).toBe('icon'));
    await fireEvent.click(screen.getByRole('button', { name: '默认关闭' }));
    await waitFor(() => expect(persisted.config.desktop.default_on).toBe(false));
    expect(persisted.config.desktop.rules.one.enabled).toBeNull();
    await openSection('provider');
    expect(screen.getByLabelText('模型')).toHaveValue('pending');
  });
  it('shows the actual MCP transport before confirming a pasted address with whitespace', async () => {
    const discover = vi.fn((_payload?: InvokePayload) => Promise.resolve(['translate']));
    overrideCommand('discover_models', discover);
    renderPanel();
    await openSection('provider');
    await fireEvent.click(await screen.findByRole('button', { name: 'MCP' }));
    await fireEvent.input(screen.getByLabelText('API 地址'), { target: { value: '  stdio:test-server  ' } });
    await fireEvent.click(screen.getByRole('button', { name: '初始化并发现工具' }));
    const dialog = screen.getByRole('dialog');
    const confirmation = dialog.textContent;
    await fireEvent.click(within(dialog).getByText('确认并初始化'));
    expect(discover).toHaveBeenCalledWith({
      config: expect.objectContaining({
        api_base_url: 'stdio:test-server',
        recipe: expect.objectContaining({
          stdio_approval: { command: 'stdio:test-server', args: [], env_name: '', use_api_key: false },
        }),
      }),
    });
    expect(confirmation).toContain('允许运行此程序');
    expect(confirmation).toContain('stdio:test-server');

    await fireEvent.change(screen.getByLabelText('服务商'), { target: { value: 'http' } });
    await fireEvent.click(screen.getByRole('button', { name: '初始化并发现工具' }));
    expect(dialog).toHaveTextContent('允许连接此 MCP 服务');
    await fireEvent.click(within(dialog).getByText('确认并初始化'));
    expect(discover).toHaveBeenCalledTimes(2);
    const http = discover.mock.calls[1][0]?.config;
    expect(http?.recipe.approved).toBe('http://127.0.0.1:8000/mcp');
    expect(http?.recipe).not.toHaveProperty('stdio_approval');
  });

  it('requires fresh MCP approval when a switched profile is missing its saved key', async () => {
    const command = 'stdio:test-server';
    const approval = { command, args: ['--stdio'], env_name: 'TEST_TOKEN', use_api_key: true };
    const recipe = {
      ...defaultRecipe(),
      args: approval.args,
      env_name: approval.env_name,
      approved: command,
      stdio_approval: approval,
    };
    const switched = {
      ...alternateConfig,
      provider: 'mcp',
      api_base_url: command,
      api_key: '',
      model: 'translate',
      available_models: ['translate'],
      recipe,
    };
    const discover = vi.fn(() => Promise.resolve(['translate']));
    overrideCommand('discover_models', discover);
    renderPanel();
    await openSection('provider');
    await screen.findByLabelText('API 地址');
    setPersisted(withBothProfiles(switched, 2));
    await screen.findByLabelText('启动命令');
    expect(screen.getByTestId('probe-provider-button')).toBeDisabled();
    expect(screen.getByRole('button', { name: '保存设置' })).toBeDisabled();
    expect(screen.getByText(/重新输入 API Key/)).toBeVisible();
    await fireEvent.click(screen.getByRole('button', { name: '初始化并发现工具' }));
    expect(discover).not.toHaveBeenCalled();
    const dialog = screen.getByRole('dialog');
    expect(dialog).toHaveTextContent(/读取.*环境变量/);
    await fireEvent.click(within(dialog).getByText('取消'));
    expect(screen.getByLabelText('翻译工具')).toHaveValue('translate');
    expect(discover).not.toHaveBeenCalled();
    await fireEvent.click(screen.getByRole('button', { name: '初始化并发现工具' }));
    await fireEvent.click(within(dialog).getByText('确认并初始化'));
    expect(discover).toHaveBeenCalledWith({
      config: expect.objectContaining({
        api_key: '',
        model: '',
        available_models: [],
        recipe: expect.objectContaining({ stdio_approval: { ...approval, use_api_key: false } }),
      }),
    });
  });

  it('clears a saved MCP key and requires confirmation before sending it to changed arguments', async () => {
    const command = 'stdio:test-server';
    const recipe = { ...defaultRecipe(), args: ['--old'], env_name: 'TEST_TOKEN', approved: command };
    persisted = snapshot({
      ...baseConfig,
      provider: 'mcp',
      api_base_url: command,
      recipe,
      model: 'translate',
      available_models: ['translate'],
    });
    const discover = vi.fn(() => Promise.resolve(['translate']));
    overrideCommand('discover_models', discover);
    renderPanel();
    await openSection('provider');
    const key = await screen.findByLabelText('API Key');
    expect(key).toHaveValue(baseConfig.api_key);
    await fireEvent.input(screen.getByLabelText('参数'), { target: { value: '--new' } });
    expect(key).toHaveValue('');
    expect(screen.getByText(/重新输入 API Key/)).toBeVisible();
    expect(screen.getByRole('button', { name: '保存设置' })).toBeDisabled();
    expect(screen.getByTestId('probe-provider-button')).toBeDisabled();
    const initialize = screen.getByRole('button', { name: '初始化并发现工具' });
    await fireEvent.click(initialize);
    const dialog = screen.getByRole('dialog');
    expect(dialog).toHaveTextContent(/读取.*环境变量/);
    await fireEvent.click(within(dialog).getByText('取消'));
    await fireEvent.input(key, { target: { value: baseConfig.api_key } });
    await fireEvent.click(initialize);
    expect(discover).not.toHaveBeenCalled();
    expect(dialog).toHaveTextContent('--new');
    expect(dialog).toHaveTextContent('TEST_TOKEN');
    expect(dialog).toHaveTextContent(/传递.*API Key/);
    expect(dialog).not.toHaveTextContent(baseConfig.api_key);
    await fireEvent.click(within(dialog).getByText('确认并初始化'));
    const approval = { command, args: ['--new'], env_name: 'TEST_TOKEN', use_api_key: true };
    expect(discover).toHaveBeenCalledTimes(1);
    expect(discover).toHaveBeenCalledWith({
      config: expect.objectContaining({
        api_key: baseConfig.api_key,
        recipe: expect.objectContaining({ approved: command, stdio_approval: approval }),
      }),
    });
    await fireEvent.change(await screen.findByLabelText('翻译工具'), { target: { value: 'translate' } });
    await fireEvent.click(screen.getByRole('button', { name: '保存设置' }));
    await waitFor(() => expect(persisted.config.recipe).toMatchObject({ args: ['--new'], stdio_approval: approval }));
    expect(persisted.config.api_key).toBe(baseConfig.api_key);
    await fireEvent.input(screen.getByLabelText('参数'), { target: { value: '--third' } });
    expect(screen.getByLabelText('API Key')).toHaveValue('');
    expect(screen.getByTestId('probe-provider-button')).toBeDisabled();
    expect(discover).toHaveBeenCalledTimes(1);
  });

  it('requires MCP authorization and invalidates it on argument, environment and address edits', async () => {
    overrideCommand('discover_models', () => Promise.resolve(['translate']));
    renderPanel();
    await openSection('provider');
    await fireEvent.click(await screen.findByRole('button', { name: 'MCP' }));
    expect(screen.getByLabelText('API Key')).toHaveValue('');
    await fireEvent.change(screen.getByLabelText('服务商'), { target: { value: 'stdio' } });
    await fireEvent.input(screen.getByLabelText('启动命令'), { target: { value: 'test-server' } });
    const discover = screen.getByRole('button', { name: '初始化并发现工具' });
    await fireEvent.click(discover);
    expect(invokeMock).not.toHaveBeenCalledWith('discover_models', expect.anything());
    await fireEvent.click(screen.getByText('确认并初始化'));
    expect(invokeMock).toHaveBeenCalledWith('discover_models', {
      config: expect.objectContaining({
        api_base_url: 'stdio:test-server',
        recipe: expect.objectContaining({ approved: 'stdio:test-server' }),
      }),
    });
    for (const [label, value] of [
      ['参数', '--tool'],
      ['环境变量名', 'TOKEN'],
      ['启动命令', 'another-server'],
    ]) {
      await fireEvent.change(await screen.findByLabelText('翻译工具'), { target: { value: 'translate' } });
      expect(screen.getByTestId('probe-provider-button')).toBeEnabled();
      await fireEvent.input(screen.getByLabelText(label), { target: { value } });
      expect(screen.getByTestId('probe-provider-button')).toBeDisabled();
      await fireEvent.click(discover);
      expect(screen.getByRole('dialog')).toBeVisible();
      await fireEvent.click(screen.getByText('确认并初始化'));
    }
  });
  it('keeps invalid service drafts out of discovery, testing and unrelated settings pages', async () => {
    renderPanel();
    await openSection('provider');
    await fireEvent.input(await screen.findByLabelText('API 地址'), { target: { value: 'https://example.invalid/?q=1' } });
    expect(screen.getByText('获取模型')).toBeDisabled();
    expect(screen.getByTestId('probe-provider-button')).toBeDisabled();
    expect(screen.getByRole('button', { name: '保存设置' })).toBeDisabled();
    expect(screen.queryByText('最终请求地址')).toBeNull();
    await openSection('privacy');
    expect(screen.queryByText(/请填写有效/)).toBeNull();
    await fireEvent.change(screen.getByLabelText('自动翻译长度上限'), { target: { value: '500' } });
    expect(persisted.config.desktop.limit).toBe(500);
    expect(persisted.config.api_base_url).toBe(baseConfig.api_base_url);
    await openSection('provider');
    expect(screen.getByLabelText('API 地址')).toHaveValue('https://example.invalid/?q=1');
  });

  it('clears the credential on address edits and discovers compatible models without it', async () => {
    overrideCommand('discover_models', () => Promise.resolve(['local-id']));
    renderPanel();
    await openSection('provider');
    await fireEvent.input(await screen.findByLabelText('API 地址'), {
      target: { value: 'https://another.invalid' },
    });
    expect(screen.getByLabelText('API Key')).toHaveValue('');
    await fireEvent.click(screen.getByRole('button', { name: '本地推理' }));
    await fireEvent.change(screen.getByLabelText('服务商'), { target: { value: 'lm' } });
    await fireEvent.click(screen.getByRole('button', { name: '获取模型' }));
    expect(invokeMock).toHaveBeenCalledWith('discover_models', {
      config: expect.objectContaining({
        provider: 'compatible',
        api_base_url: 'http://127.0.0.1:1234/v1',
        api_key: '',
      }),
    });
    await fireEvent.input(screen.getByLabelText('模型'), { target: { value: 'manual-model' } });
    expect(screen.getByTestId('probe-provider-button')).toBeEnabled();
  });
  it('starts with zero shortcuts, no automatic reads, and never installs a key when enabling selection', async () => {
    persisted = snapshot({ ...baseConfig, hotkey: createDefaultAppConfig().hotkey });
    renderPanel();
    await openSection('general');
    expect(await screen.findByLabelText('快捷键')).toHaveValue('');
    expect(screen.getByRole('switch', { name: '复制后翻译' })).not.toBeChecked();
    const select = screen.getByLabelText('划词翻译');
    await fireEvent.change(select, { target: { value: 'instant' } });
    expect(select).toHaveValue('off');
    expect(screen.getByRole('dialog')).toHaveTextContent('无需复制');
    await fireEvent.click(screen.getByText('取消'));
    expect(invokeMock).not.toHaveBeenCalledWith('save_config', expect.anything());
    await fireEvent.change(select, { target: { value: 'instant' } });
    await fireEvent.click(screen.getByText('启用划词'));
    expect(persisted.config).toMatchObject({
      hotkey: '', aura_mode_enabled: false, desktop: { selection: 'instant', delay: 300 },
    });
    expect(select).toHaveValue('instant');
    expect(screen.queryByRole('button', { name: '保存设置' })).toBeNull();
    await fireEvent.click(screen.getByRole('switch', { name: '复制后翻译' }));
    expect(persisted.config).toMatchObject({ aura_mode_enabled: true, desktop: { selection: 'instant' } });
    await fireEvent.change(select, { target: { value: 'modifier' } });
    await fireEvent.change(screen.getByLabelText('划词时按住'), { target: { value: 'Shift' } });
    expect(persisted.config.desktop).toMatchObject({ selection: 'modifier', modifier: 'Shift' });
    await fireEvent.change(select, { target: { value: 'icon' } });
    expect(persisted.config.desktop.selection).toBe('icon');
    await fireEvent.change(select, { target: { value: 'off' } });
    expect(persisted.config).toMatchObject({ aura_mode_enabled: true, desktop: { selection: 'off' } });
    expect(screen.queryByLabelText('划词后等待')).toBeNull();
  });

  it('saves selection, font, size, and shortcut removal independently of a different service draft', async () => {
    const view = renderPanel();
    await openSection('provider');
    await fireEvent.input(await screen.findByLabelText('API 地址'), { target: { value: 'https://draft.invalid' } });
    await fireEvent.input(screen.getByLabelText('模型'), { target: { value: 'draft-only' } });
    await openSection('general');
    await fireEvent.click(screen.getByRole('button', { name: '移除快捷键' }));
    expect(persisted.config.hotkey).toBe('');
    await fireEvent.change(screen.getByLabelText('划词翻译'), { target: { value: 'instant' } });
    expect(screen.getByRole('dialog')).toHaveTextContent('api.deepseek.com');
    expect(screen.getByRole('dialog')).not.toHaveTextContent('draft.invalid');
    await fireEvent.click(screen.getByText('启用划词'));
    expect(persisted.config.desktop.selection).toBe('instant');
    expect(screen.queryByLabelText('字体')).toBeNull();
    await openSection('system');
    await fireEvent.change(screen.getByLabelText('字体'), { target: { value: 'serif' } });
    expect(persisted.config.desktop.face).toBe('serif');
    await openSection('general');
    for (const [label, value] of [['译文字号', '20'], ['划词后等待', '400'], ['Aura 浮窗不透明度', '90']]) {
      const range = screen.getByRole('slider', { name: label });
      await fireEvent.input(range, { target: { value } });
      await fireEvent.change(range, { target: { value } });
    }
    expect(persisted.config).toMatchObject({
      hotkey: '', model: baseConfig.model, api_base_url: baseConfig.api_base_url, api_key: baseConfig.api_key,
      desktop: { selection: 'instant', face: 'serif', font: 20, delay: 400, opacity: 90 },
    });
    expect(invokeMock.mock.calls.filter(([command]) => command === 'save_config')).toHaveLength(6);
    await openSection('provider');
    expect(screen.getByLabelText('模型')).toHaveValue('draft-only');
    expect(screen.getByLabelText('API 地址')).toHaveValue('https://draft.invalid');
    view.unmount();
    renderPanel();
    await openSection('system');
    expect(await screen.findByLabelText('字体')).toHaveValue('serif');
    await openSection('general');
    expect(screen.getByLabelText('划词翻译')).toHaveValue('instant');
    expect(screen.getByLabelText('快捷键')).toHaveValue('');
  });

  it('restores selection, typeface, application and shortcut controls after write failures', async () => {
    overrideCommand('applications', () => Promise.resolve([{ id: 'editor', name: '编辑器' }]));
    overrideCommand('save_config', () => Promise.reject('write failed'));
    renderPanel();
    await openSection('general');
    const selection = await screen.findByLabelText('划词翻译');
    await fireEvent.change(selection, { target: { value: 'instant' } });
    await fireEvent.click(screen.getByText('启用划词'));
    expect(await screen.findByRole('alert')).toHaveTextContent('无法保存');
    expect(selection).toHaveValue('off');
    await fireEvent.change(selection, { target: { value: 'instant' } });
    expect(screen.getByRole('dialog')).toBeVisible();
    await fireEvent.click(screen.getByText('取消'));
    expect(screen.queryByLabelText('字体')).toBeNull();
    await openSection('system');
    await fireEvent.change(screen.getByLabelText('字体'), { target: { value: 'serif' } });
    expect(screen.getByLabelText('字体')).toHaveValue('system');
    await openSection('general');
    await fireEvent.click(screen.getByRole('button', { name: '移除快捷键' }));
    expect(screen.getByLabelText('快捷键')).toHaveValue('CmdOrCtrl+T');
    await openSection('apps');
    const app = await screen.findByRole('switch', { name: '编辑器 自动翻译' });
    await fireEvent.click(app);
    expect(app).toBeChecked();
    await fireEvent.click(screen.getByRole('button', { name: '设置 编辑器' }));
    expect(screen.queryByLabelText('应用划词方式')).toBeNull();
    await fireEvent.click(screen.getByText('前往触发与显示'));
    expect(screen.getByLabelText('划词翻译')).toHaveValue('off');
    expect(persisted.config).toEqual(baseConfig);
  });

  it('ignores a delayed close from the previous consent dialog and keeps the new button until persistence finishes', async () => {
    const pending = deferred<FixtureSnapshot>();
    overrideCommand('save_config', () => pending.promise);
    renderPanel();
    await openSection('provider');
    await fireEvent.input(await screen.findByLabelText('模型'), { target: { value: 'unsaved-model' } });
    await openSection('general');
    const select = screen.getByLabelText('划词翻译');
    await fireEvent.change(select, { target: { value: 'instant' } });
    const dialog = screen.getByRole('dialog');
    await fireEvent.click(within(dialog).getByText('取消'));
    await fireEvent.change(select, { target: { value: 'instant' } });
    const confirm = within(screen.getByRole('dialog')).getByRole('button', { name: '启用划词' });
    // Native WebView2 dispatches this event later, after the next showModal().
    await fireEvent(dialog, new Event('close'));
    expect(confirm).toBeVisible();
    await fireEvent.click(confirm);
    expect(confirm).toBeVisible();
    expect(confirm).toBeDisabled();
    expect(select).toHaveValue('off');
    await fireEvent.click(confirm);
    expect(invokeMock.mock.calls.filter(([name]) => name === 'save_config')).toHaveLength(1);
    expect(invokeMock).toHaveBeenCalledWith('save_config', {
      expectedRevision: 1,
      config: expect.objectContaining({
        model: baseConfig.model, aura_mode_enabled: false, desktop: expect.objectContaining({ selection: 'instant' }),
      }),
    });
    const saved = snapshot({ ...baseConfig, desktop: { ...defaultDesktop(), selection: 'instant' } }, baseProfileStore, readyStatus, 2);
    setPersisted(saved);
    pending.resolve(saved);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(select).toHaveValue('instant');
    await openSection('provider');
    expect(screen.getByLabelText('模型')).toHaveValue('unsaved-model');
  });

  it('invalidates selection consent if the committed destination changes in the meantime', async () => {
    renderPanel();
    await openSection('general');
    await fireEvent.change(await screen.findByLabelText('划词翻译'), { target: { value: 'instant' } });
    setPersisted(withBothProfiles(alternateConfig, 2));
    expect(await screen.findByText('设置已变更，请取消后重新选择。')).toBeVisible();
    expect(screen.getByText('启用划词')).toBeDisabled();
    expect(invokeMock).not.toHaveBeenCalledWith('save_config', expect.anything());
  });

  it('keeps all retention controls on history and immediately applies both local-only transitions', async () => {
    renderPanel();
    await openSection('privacy');
    expect(screen.queryByLabelText('保存范围')).toBeNull();
    await fireEvent.click(await screen.findByRole('switch', { name: '仅在本机翻译' }));
    await fireEvent.click(screen.getByText('确认启用'));
    expect(persisted.config.desktop.local_only).toBe(true);
    await openSection('history');
    await screen.findByTestId('history-list');
    await fireEvent.change(screen.getByLabelText('保存范围'), { target: { value: 'none' } });
    expect(screen.queryByText('最多保留')).toBeNull();
    expect(screen.queryByText('保留时长')).toBeNull();
    expect(screen.getByTestId('history-list')).toHaveTextContent('Hello world');
    expect(persisted.config).toMatchObject({ desktop: { local_only: true, history: 'none' } });
    await openSection('provider');
    expect(screen.getByTestId('probe-provider-button')).toBeDisabled();
    expect(screen.getByText('获取模型')).toBeDisabled();
    expect(screen.getByRole('button', { name: '保存设置' })).toBeDisabled();
    await openSection('privacy');
    await fireEvent.click(screen.getByRole('switch', { name: '仅在本机翻译' }));
    expect(persisted.config.desktop.local_only).toBe(true);
    await fireEvent.click(screen.getByText('允许联网'));
    expect(persisted.config.desktop.local_only).toBe(false);
  });

  it('refreshes history after each retention update, confirming when existing entries could be lost', async () => {
    const read = vi.fn(() => Promise.resolve(persisted.config.desktop.days ? [] : baseHistoryEntries));
    overrideCommand('get_translation_history', read);
    renderPanel();
    await openSection('history');
    await screen.findByTestId('history-list');
    await fireEvent.change(screen.getByLabelText('最多保留'), { target: { value: '100' } });
    expect(persisted.config.desktop.keep).toBe(100);
    expect(read).toHaveBeenCalledTimes(2);
    await fireEvent.change(screen.getByLabelText('保留时长'), { target: { value: '7' } });
    expect(screen.getByRole('dialog')).toHaveTextContent('永久删除');
    expect(persisted.config.desktop.days).toBe(0);
    await fireEvent.click(screen.getByText('确认更改'));
    expect(persisted.config.desktop.days).toBe(7);
    expect(read).toHaveBeenCalledTimes(3);
    expect(await screen.findByTestId('history-empty')).toBeVisible();
    await openSection('overview');
    expect(historyChanged).toBeUndefined();
  });

  it('switches the interface language without translating user profile names or changing endpoints', async () => {
    persisted.profiles.profiles[0].name = '通用设置';
    renderPanel();
    await openSection('system');
    await fireEvent.change(await screen.findByLabelText('界面语言'), { target: { value: 'en' } });
    expect(await screen.findByRole('heading', { name: 'General settings' })).toBeVisible();
    expect(document.documentElement.lang).toBe('en');
    expect(screen.getByText('Import backup')).toBeVisible();
    expect(screen.getByLabelText('Proxy mode')).toBeVisible();
    expect(persisted.config).toMatchObject({ api_key: 'sk-test', api_base_url: baseConfig.api_base_url, desktop: { language: 'en' } });
    await openSection('profiles');
    expect(screen.getByRole('heading', { name: 'Translation profiles' })).toBeVisible();
    expect(screen.getAllByText('通用设置').length).toBeGreaterThan(0);
    await openSection('system');
    await fireEvent.change(screen.getByLabelText('Interface language'), { target: { value: 'zh-CN' } });
    expect(await screen.findByRole('heading', { name: '通用设置' })).toBeVisible();
    expect(document.documentElement.lang).toBe('zh-CN');
  });

  it('recovers only a confirmed damaged file and refreshes the settings revision', async () => {
    let pending = true;
    overrideCommand('get_settings_snapshot', () => Promise.resolve({
      ...snapshot(), revision: pending ? 1 : 2, recovery_files: pending ? ['profiles', 'history'] : ['history'],
    }));
    overrideCommand('recover_data_file', () => { pending = false; return Promise.resolve('profiles.json.recovery-1.bak'); });
    renderPanel();
    await fireEvent.click(await screen.findByText('修复翻译方案'));
    expect(screen.getByRole('dialog')).toHaveTextContent('profiles.json');
    expect(screen.getByRole('dialog')).toHaveTextContent('.bak');
    expect(screen.getByRole('dialog')).toHaveTextContent('敏感信息');
    await fireEvent.click(within(screen.getByRole('dialog')).getByText('取消'));
    expect(invokeMock).not.toHaveBeenCalledWith('recover_data_file', expect.anything());
    await fireEvent.click(screen.getByText('修复翻译方案'));
    await fireEvent.click(within(screen.getByRole('dialog')).getByText('备份并重置'));
    expect(invokeMock).toHaveBeenCalledWith('recover_data_file', { target: 'profiles', expectedRevision: 1 });
    expect(await screen.findByText(/已恢复.*profiles.json.recovery-1.bak/)).toBeVisible();
    expect(screen.queryByText('修复翻译方案')).toBeNull();
    expect(screen.getByText('修复历史记录')).toBeVisible();
  });

  it('keeps a failed recovery available and hides raw errors from the user', async () => {
    overrideCommand('get_settings_snapshot', () => Promise.resolve({ ...snapshot(), recovery_files: ['config'] }));
    overrideCommand('recover_data_file', () => Promise.reject('synthetic-sensitive-error'));
    renderPanel();
    await fireEvent.click(await screen.findByText('修复应用设置'));
    expect(screen.getByRole('dialog')).toHaveTextContent('仅在本机');
    await fireEvent.click(within(screen.getByRole('dialog')).getByText('备份并重置'));
    expect(await screen.findByText(/未能修复文件/)).toBeVisible();
    expect(screen.getByText('修复应用设置')).toBeEnabled();
    expect(screen.queryByText(/synthetic-sensitive-error/)).toBeNull();
  });

  it('previews an import without sending profile data and requires the current ticket', async () => {
    overrideCommand('preview_backup', () => Promise.resolve({ ticket: 7, profiles: 2, rules: 1, skipped: 3 }));
    overrideCommand('commit_backup', () => Promise.resolve());
    overrideCommand('cancel_backup', () => Promise.resolve());
    renderPanel();
    await openSection('system');
    await fireEvent.click(await screen.findByText('导入备份'));
    expect(invokeMock).toHaveBeenCalledWith('preview_backup', { expectedRevision: 1 });
    expect(screen.getByRole('dialog')).toHaveTextContent('2 个方案');
    expect(screen.getByRole('dialog')).toHaveTextContent('跳过 3 条');
    expect(invokeMock).not.toHaveBeenCalledWith('commit_backup', expect.anything());
    await fireEvent.click(within(screen.getByRole('dialog')).getByText('取消'));
    expect(invokeMock).toHaveBeenCalledWith('cancel_backup', { ticket: 7 });
    await fireEvent.click(screen.getByText('导入备份'));
    await fireEvent.click(within(screen.getByRole('dialog')).getByText('确认导入'));
    expect(invokeMock).toHaveBeenCalledWith('commit_backup', { ticket: 7 });
    expect(await screen.findByText(/已导入.*请检查服务地址/)).toBeVisible();
  });

  it('asks before export and lets the native side choose the file', async () => {
    overrideCommand('export_backup', () => Promise.resolve(true));
    renderPanel();
    await openSection('system');
    await fireEvent.click(await screen.findByText('导出备份'));
    expect(screen.getByRole('dialog')).toHaveTextContent('提示词');
    expect(invokeMock).not.toHaveBeenCalledWith('export_backup', expect.anything());
    await fireEvent.click(within(screen.getByRole('dialog')).getByText('选择保存位置'));
    expect(invokeMock).toHaveBeenCalledWith('export_backup', { expectedRevision: 1 });
    expect(await screen.findByText('已导出脱敏备份。')).toBeVisible();
  });

  it('resets desktop preferences while preserving privacy, credentials and routing', async () => {
    persisted.config.desktop = { ...defaultDesktop(), local_only: true, history: 'none',
      selection: 'icon', theme: 'dark', default_on: false, proxy: { mode: 'direct' } };
    persisted.config.aura_mode_enabled = true;
    renderPanel();
    await openSection('system');
    await fireEvent.click(await screen.findByText('重置偏好设置'));
    expect(persisted.config.desktop.theme).toBe('dark');
    await fireEvent.click(within(screen.getByRole('dialog')).getByText('确认重置'));
    expect(persisted.config).toMatchObject({ hotkey: '', api_key: 'sk-test', aura_mode_enabled: false,
      desktop: { theme: 'system', selection: 'off', history: 'none', local_only: true, default_on: false, proxy: { mode: 'direct' } } });
  });

  it('can remove an old login path even when disabled in Task Manager', async () => {
    let removed = false;
    overrideCommand('get_autostart', () => Promise.resolve({
      enabled: false, registered: !removed, stale: !removed, blocked: !removed,
    }));
    overrideCommand('set_autostart', () => {
      removed = true;
      return Promise.resolve();
    });
    renderPanel();
    await openSection('system');
    expect(await screen.findByRole('switch', { name: '开机启动' })).not.toBeChecked();
    expect(screen.getByText(/任务管理器/)).toBeVisible();
    await fireEvent.click(screen.getByRole('button', { name: '移除启动项' }));
    expect(invokeMock).toHaveBeenCalledWith('set_autostart', { enabled: false });
    expect(screen.queryByText(/任务管理器/)).toBeNull();
  });

  it('copies native diagnostic codes without sending any settings', async () => {
    overrideCommand('copy_diagnostics', () => Promise.resolve());
    renderPanel();
    await openSection('about');
    await fireEvent.click(await screen.findByRole('button', { name: '复制脱敏诊断摘要' }));
    expect(invokeMock).toHaveBeenCalledWith('copy_diagnostics');
    expect(await screen.findByText('已复制脱敏诊断摘要。')).toBeVisible();
  });

  it('only persists explicit credential-free proxy settings', async () => {
    renderPanel();
    await openSection('system');
    const mode = await screen.findByLabelText('代理模式');
    expect(mode).toHaveValue('system');
    await fireEvent.change(mode, { target: { value: 'custom' } });
    const address = screen.getByLabelText('代理地址');
    await fireEvent.input(address, { target: { value: 'http://a:b@proxy:8080' } });
    await fireEvent.click(screen.getByText('保存代理'));
    expect(screen.getByText(/不含账号、密码和路径/)).toBeVisible();
    expect(invokeMock.mock.calls.some(([name]) => name === 'save_config')).toBe(false);
    await fireEvent.input(address, { target: { value: 'socks5://127.0.0.1:1080' } });
    await fireEvent.click(screen.getByText('保存代理'));
    expect(persisted.config.desktop.proxy).toEqual({ mode: 'custom', url: 'socks5://127.0.0.1:1080' });
    await fireEvent.change(mode, { target: { value: 'direct' } });
    await fireEvent.click(screen.getByText('保存代理'));
    expect(persisted.config.desktop.proxy).toEqual({ mode: 'direct' });
  });

  it('reads autostart back and previews appearance', async () => {
    let enabled = false;
    overrideCommand('get_autostart', () => Promise.resolve({ enabled, registered: enabled, stale: false, blocked: false }));
    overrideCommand('set_autostart', () => {
      enabled = true;
      return Promise.resolve();
    });
    renderPanel();
    await openSection('system');
    const toggle = await screen.findByRole('switch', { name: '开机启动' });
    await fireEvent.click(toggle);
    await waitFor(() => expect(toggle).toBeChecked());
    expect(invokeMock).toHaveBeenCalledWith('set_autostart', { enabled: true });
    await fireEvent.click(screen.getByRole('button', { name: '深色' }));
    expect(document.documentElement.dataset.theme).toBe('dark');
    expect(persisted.config.desktop.theme).toBe('dark');
    await fireEvent.click(screen.getByRole('switch', { name: '减少动态效果' }));
    await fireEvent.click(screen.getByRole('switch', { name: '关闭仪表盘时隐藏到托盘' }));
    expect(persisted.config.desktop).toMatchObject({ reduced: true, hide_on_close: false });
    await fireEvent.click(screen.getByRole('button', { name: '跟随系统' }));
    expect(document.documentElement.style.getPropertyValue('--color-aura-bg')).toBe('');
  });
});
