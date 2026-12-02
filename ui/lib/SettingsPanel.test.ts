import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { tick } from 'svelte';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import SettingsPanel from './SettingsPanel.svelte';

const invokeMock = vi.fn();

vi.mock('@tauri-apps/api/core', () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

const baseConfig = {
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
  aura_mode: 'ready',
  global_shortcut: 'ready',
  manual_translation_in_settings: false,
};

const waylandCapabilities = {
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
  return { config, profiles, runtime_status: runtimeStatus, revision };
}

type FixtureSnapshot = ReturnType<typeof snapshot>;
type SettingsEventHandler = (event: { payload: typeof baseConfig }) => void;
type EventSubscription =
  | [event: 'config-updated', listener: SettingsEventHandler]
  | [event: 'translation-history-changed', listener: () => void];

let persisted: FixtureSnapshot;
let settingsUpdated: SettingsEventHandler | undefined;
let historyChanged: (() => void) | undefined;
let systemCapabilities: typeof desktopCapabilities;
let guestTrialAvailable: boolean;

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn((...[event, listener]: EventSubscription) => {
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

async function openSection(section: 'general' | 'provider' | 'profiles' | 'history') {
  await fireEvent.click(await screen.findByTestId(`settings-nav-${section}`));
}

describe('SettingsPanel', () => {
  beforeEach(() => {
    invokeMock.mockReset();
    persisted = snapshot();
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
        case 'copy_result_to_clipboard':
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

  it('loads the four permanent settings categories', async () => {
    renderPanel({
      hotkeyConflictMessage: '无法注册 "Alt+Shift+T"：已被占用。',
    });

    const nav = await screen.findByRole('navigation', { name: '设置类别' });
    expect(within(nav).getAllByRole('button').map((button) => button.textContent?.trim())).toEqual([
      '通用', '翻译服务', '配置方案', '历史记录',
    ]);
    expect(screen.getByTestId('settings-nav-general')).toHaveAttribute('aria-pressed', 'true');
    expect(await screen.findByRole('heading', { name: '默认翻译语言' })).toBeInTheDocument();
    expect(invokeMock).toHaveBeenCalledWith('get_settings_snapshot');
    expect(invokeMock).toHaveBeenCalledWith('get_guest_trial_status');
    expect(invokeMock).not.toHaveBeenCalledWith('get_translation_history');

    await fireEvent.click(screen.getByTestId('settings-nav-provider'));
    expect(screen.getByTestId('settings-nav-provider')).toHaveAttribute('aria-pressed', 'true');

    await openSection('history');
    expect(await screen.findByTestId('history-list')).toHaveTextContent('Hello world');
    expect(invokeMock).toHaveBeenCalledWith('get_translation_history');

    await openSection('profiles');
    expect(await screen.findByTestId('profile-list')).toHaveTextContent('Default');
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

  it('switches to plaintext fallback storage and saves the selection', async () => {
    renderPanel();
    await openSection('provider');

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
    expect(input).toHaveValue('CmdOrCtrl+K');
  });

  it('loads and saves the aura mode preference', async () => {
    renderPanel();
    await openSection('general');

    const auraSwitch = await screen.findByRole('switch', { name: /Aura 模式/ });
    expect(auraSwitch).toHaveAttribute('aria-checked', 'false');

    await fireEvent.click(auraSwitch);
    await fireEvent.click(screen.getByRole('button', { name: /保存设置/ }));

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

    const auraSwitch = await screen.findByRole('switch', { name: /Aura/ });
    expect(auraSwitch).toHaveAttribute('aria-checked', 'false');
    expect(auraSwitch).toBeDisabled();
    expect(screen.getByTestId('aura-mode-platform-note')).toHaveTextContent('不支持');
    expect(screen.getByLabelText('快捷键', { exact: true })).toBeDisabled();
    await fireEvent.click(screen.getByRole('button', { name: '打开翻译' }));
    expect(invokeMock).toHaveBeenCalledWith('open_translation_editor');

    await fireEvent.click(auraSwitch);
    await fireEvent.click(screen.getByRole('button', { name: /保存设置/ }));

    expect(invokeMock).toHaveBeenCalledWith(
      'save_config',
      expect.objectContaining({
        config: expect.objectContaining({ aura_mode_enabled: false }),
      }),
    );
  });

  it('loads and saves the sensitive clipboard guard preference', async () => {
    renderPanel();
    await openSection('general');

    const guardSwitch = await screen.findByRole('switch', { name: /敏感剪贴板保护/ });
    expect(guardSwitch).toHaveAttribute('aria-checked', 'true');

    await fireEvent.click(guardSwitch);
    await fireEvent.click(screen.getByRole('button', { name: /保存设置/ }));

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

    const pinSwitch = await screen.findByRole('switch', { name: /固定窗口/ });
    expect(pinSwitch).toHaveAttribute('aria-checked', 'false');

    await fireEvent.click(pinSwitch);
    await fireEvent.click(screen.getByRole('button', { name: /保存设置/ }));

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

    expect(await screen.findByRole('heading', { name: '连接设置' })).toBeInTheDocument();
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

  it('loads the stored provider key when switching providers', async () => {
    renderPanel();
    await openSection('provider');

    const providerSelect = await screen.findByRole('combobox', { name: '服务商' });
    await fireEvent.change(providerSelect, { target: { value: 'openrouter' } });

    expect(invokeMock).toHaveBeenCalledWith('load_provider_api_key', {
      provider: 'openrouter',
      profileId: 'default',
    });
    await waitFor(() => {
      expect(screen.getByDisplayValue('sk-loaded')).toBeInTheDocument();
    });
  });

  it('waits for provider defaults before creating a translation profile', async () => {
    const defaults = deferred<{ base_url: string; models: string[] }>();
    overrideCommand('get_provider_defaults', () => defaults.promise);
    persisted = withBothProfiles(baseConfig, 1);
    renderPanel();

    await openSection('provider');
    await fireEvent.change(await screen.findByLabelText('服务商', { exact: true }), { target: { value: 'ollama' } });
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

  it('creates and renames a translation profile while global edits wait for Save', async () => {
    overrideCommand('create_translation_profile', (payload) => {
      const profile = {
        ...baseProfileStore.profiles[0],
        id: 'focus-jp',
        name: payload?.name ?? 'Focus JP',
        model: payload?.config?.model ?? baseConfig.model,
      };
      const profiles = { active_profile_id: profile.id, profiles: [profile, ...baseProfileStore.profiles] };
      setPersisted(snapshot({ ...baseConfig, active_profile_id: profile.id, model: profile.model }, profiles, readyStatus, 2));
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
    const shortcut = await screen.findByLabelText('快捷键', { exact: true });
    await fireEvent.keyDown(shortcut, { key: 'y', ctrlKey: true });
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
        expectedRevision: 1,
        config: expect.objectContaining({
          active_profile_id: 'default', model: 'focus-model', hotkey: 'CmdOrCtrl+Y', notifications_enabled: false,
        }),
      }),
    );

    await waitFor(() => expect(screen.getByPlaceholderText('配置方案名称')).toHaveValue('Focus JP'));
    expect(persisted.config).toMatchObject({
      active_profile_id: 'focus-jp', model: 'focus-model', hotkey: baseConfig.hotkey, notifications_enabled: true,
    });
    expect(screen.getByText('有未保存的更改')).toBeInTheDocument();
    expect(screen.queryByTestId('settings-profile-conflict')).not.toBeInTheDocument();
    expect(invokeMock).not.toHaveBeenCalledWith('save_config', expect.anything());
    await openSection('general');
    expect(screen.getByLabelText('快捷键', { exact: true })).toHaveValue('CmdOrCtrl+Y');
    expect(screen.getByRole('switch', { name: '后台翻译通知' })).not.toBeChecked();
    await fireEvent.click(screen.getByRole('button', { name: '保存设置' }));
    await waitFor(() => expect(screen.getByText('设置已保存')).toBeInTheDocument());
    expect(invokeMock).toHaveBeenCalledWith('save_config', {
      expectedRevision: 2,
      config: expect.objectContaining({
        active_profile_id: 'focus-jp', model: 'focus-model', hotkey: 'CmdOrCtrl+Y', notifications_enabled: false,
      }),
    });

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

  it('keeps the global draft with the created profile when a foreign profile becomes active', async () => {
    persisted = withBothProfiles(baseConfig, 1);
    overrideCommand('create_translation_profile', () => {
      const profile = { ...baseProfileStore.profiles[0], id: 'new-profile', name: '新方案' };
      const profiles = [...persisted.profiles.profiles, profile];
      const created = snapshot({ ...baseConfig, active_profile_id: profile.id }, {
        active_profile_id: profile.id, profiles,
      }, readyStatus, 2);
      setPersisted(created);
      setPersisted(snapshot(alternateConfig, { active_profile_id: alternateConfig.active_profile_id, profiles }, readyStatus, 3));
      return Promise.resolve(created);
    });

    renderPanel();
    await fireEvent.keyDown(await screen.findByLabelText('快捷键', { exact: true }), { key: 'y', ctrlKey: true });
    await openSection('profiles');
    await fireEvent.input(await screen.findByPlaceholderText('配置方案名称'), { target: { value: '新方案' } });
    await fireEvent.click(screen.getByRole('button', { name: '另存为新方案' }));

    const conflict = await screen.findByTestId('settings-profile-conflict');
    expect(conflict).toHaveTextContent('当前使用「第二方案」。此处保留「新方案」的未保存更改。');
    await openSection('general');
    expect(screen.getByLabelText('快捷键', { exact: true })).toHaveValue('CmdOrCtrl+Y');
    expect(screen.getByRole('button', { name: '保存设置' })).toBeDisabled();
  });

  it('retries, copies, deletes, and clears history entries from the history section', async () => {
    const firstView = renderPanel();
    await openSection('history');

    expect(await screen.findByTestId('history-list')).toHaveTextContent('Hello world');

    await fireEvent.click(screen.getByTestId('history-retry-history-1'));
    expect(invokeMock).toHaveBeenCalledWith('replay_translation_history_entry', {
      entryId: 'history-1',
      retryWithOriginal: true,
    });

    await fireEvent.click(screen.getByTestId('history-copy-history-1'));
    expect(invokeMock).toHaveBeenCalledWith('copy_result_to_clipboard', {
      text: '你好，世界',
    });

    await fireEvent.click(screen.getByTestId('history-delete-history-1'));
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
    expect(await screen.findByRole('heading', { name: '默认翻译语言' })).toBeInTheDocument();
    expect(invokeMock).not.toHaveBeenCalledWith('get_translation_history');

    await openSection('history');
    expect(await screen.findByText('正在加载翻译历史…')).toHaveAttribute('role', 'status');
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('get_translation_history'));
    expect(screen.queryByTestId('history-empty')).not.toBeInTheDocument();
    history.reject(new Error('history command unavailable'));
    expect(await screen.findByText('无法加载翻译历史。')).toHaveAttribute('role', 'alert');

    await openSection('general');
    expect(await screen.findByRole('heading', { name: '默认翻译语言' })).toBeInTheDocument();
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
    const sample = within(feedback).getByText('مرحبًا بالعالم!');
    expect(sample).toHaveAttribute('lang', 'ar');
    expect(sample).toHaveAttribute('dir', 'auto');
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
    await waitFor(() => expect(screen.getByRole('switch', { name: /固定窗口/ })).toBeChecked());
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

  it('refreshes and retains a draft when Save detects a switch before the Settings event', async () => {
    persisted = withBothProfiles(baseConfig, 1);
    renderPanel();
    await openSection('provider');
    await fireEvent.input(await screen.findByLabelText('模型', { exact: true }), { target: { value: 'my-draft' } });
    setPersisted(withBothProfiles(alternateConfig, 2), false);
    await fireEvent.click(screen.getByRole('button', { name: '保存设置' }));

    expect(await screen.findByTestId('settings-profile-conflict')).toHaveTextContent('第二方案');
    expect(screen.getByLabelText('模型', { exact: true })).toHaveValue('my-draft');
    expect(screen.getByRole('button', { name: '保存设置' })).toBeDisabled();
    expect(persisted.config).toBe(alternateConfig);
  });

  it('saves the background notification preference', async () => {
    renderPanel();

    const toggle = await screen.findByTestId('notifications-toggle');
    expect(toggle).toHaveAttribute('aria-checked', 'true');

    await fireEvent.click(toggle);
    await fireEvent.click(screen.getByRole('button', { name: /保存设置/ }));

    expect(invokeMock).toHaveBeenCalledWith(
      'save_config',
      expect.objectContaining({
        config: expect.objectContaining({ notifications_enabled: false }),
      }),
    );
  });

  it('marks the notification preference as unsaved until it is saved', async () => {
    // Saving immediately after toggling hid the fact that the toggle was missing from the
    // dirty-state snapshot, so the footer claimed the config was already synced and closing the
    // window discarded the change.
    renderPanel();

    const toggle = await screen.findByTestId('notifications-toggle');
    expect(screen.queryByText('有未保存的更改')).not.toBeInTheDocument();

    await fireEvent.click(toggle);
    await waitFor(() => {
      expect(screen.getByText('有未保存的更改')).toBeInTheDocument();
    });

    await fireEvent.click(screen.getByRole('button', { name: /保存设置/ }));

    await waitFor(() => {
      expect(screen.getByText('设置已保存')).toBeInTheDocument();
    });
  });
});
