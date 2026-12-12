import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import Page from '../routes/+page.svelte';
import { defaultDesktop } from './appConfig';

let windowLabel: 'translation' | 'settings' = 'translation';

const invokeMock = vi.fn();
const listenMock = vi.fn();
const onMovedMock = vi.fn();
const onResizedMock = vi.fn();
const closeMock = vi.fn();
const hideMock = vi.fn();
const outerPositionMock = vi.fn();
const outerSizeMock = vi.fn();
const scaleFactorMock = vi.fn();

vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({
    label: windowLabel,
    close: closeMock,
    hide: hideMock,
    onMoved: onMovedMock,
    onResized: onResizedMock,
    onCloseRequested: async () => () => {},
    outerPosition: outerPositionMock,
    outerSize: outerSizeMock,
    scaleFactor: scaleFactorMock,
    setSize: vi.fn(),
    startResizeDragging: vi.fn(),
  }),
  LogicalSize: class LogicalSize {
    constructor(
      public width: number,
      public height: number,
    ) {}
  },
}));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: (...args: unknown[]) => listenMock(...args),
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

const readyStatus = {
  level: 'ready',
  summary: 'Aura 已准备好使用 DeepSeek 和模型 deepseek-chat 翻译。',
  can_translate_now: true,
  checklist: [],
};

const profileStore = {
  active_profile_id: 'default',
  profiles: [
    {
      id: 'default',
      name: 'Default',
      provider: 'deepseek',
      model: 'deepseek-chat',
      source_lang: 'auto',
      target_lang: 'Chinese',
      api_key_storage: 'system',
      api_base_url: 'https://api.deepseek.com',
      available_models: ['deepseek-chat', 'deepseek-reasoner'],
      api_key: '',
    },
  ],
};

describe('root page window routing', () => {
  beforeEach(() => {
    windowLabel = 'translation';
    invokeMock.mockReset();
    listenMock.mockReset();
    onMovedMock.mockReset();
    onResizedMock.mockReset();
    closeMock.mockReset();
    hideMock.mockReset();
    outerPositionMock.mockReset();
    outerSizeMock.mockReset();
    scaleFactorMock.mockReset();

    listenMock.mockResolvedValue(() => {});
    onMovedMock.mockResolvedValue(() => {});
    onResizedMock.mockResolvedValue(() => {});
    closeMock.mockResolvedValue(undefined);
    hideMock.mockResolvedValue(undefined);
    outerPositionMock.mockResolvedValue({ x: 160, y: 120 });
    outerSizeMock.mockResolvedValue({ width: 480, height: 680 });
    scaleFactorMock.mockResolvedValue(1);
    vi.spyOn(console, 'error').mockImplementation(() => {});
    invokeMock.mockImplementation((command: string) => {
      switch (command) {
        case 'get_config':
          return Promise.resolve(baseConfig);
        case 'get_system_capabilities':
          return Promise.resolve({
            aura_mode: 'ready',
            global_shortcut: 'ready',
            manual_translation_in_settings: false,
          });
        case 'get_settings_snapshot':
          return Promise.resolve({ config: baseConfig, revision: 1, runtime_status: readyStatus, profiles: profileStore });
        case 'get_translation_history':
          return Promise.resolve([]);
        case 'open_translation_editor':
        case 'mark_ui_ready':
          return Promise.resolve(undefined);
        default:
          // Returning undefined here let a missing mock surface only as an unhandled rejection,
          // which does not fail any assertion but does fail the run.
          return Promise.reject(new Error(`unmocked command in test: ${command}`));
      }
    });
  });

  afterEach(() => {
    vi.mocked(console.error).mockRestore();
  });

  it('does not mount the translation popup while bootstrapping the settings window', async () => {
    windowLabel = 'settings';

    render(Page);

    expect(screen.queryByTestId('popup-status-bar')).not.toBeInTheDocument();
    expect(await screen.findByTestId('settings-workspace')).toBeInTheDocument();

    await waitFor(() => {
      const readyCalls = invokeMock.mock.calls.filter(([command]) => command === 'mark_ui_ready');
      expect(readyCalls).toHaveLength(1);
    });
  });

  it.each([true, false])('shows the background selection failure on the initial page (service ready: %s)', async ready => {
    windowLabel = 'settings';
    type Status = { revision: number; message: string | null };
    let receive: ((event: { payload: Status }) => void) | undefined;
    listenMock.mockImplementation(async (event: string, listener: typeof receive) => {
      if (event === 'selection-status') receive = listener;
      return () => {};
    });
    const fallback = invokeMock.getMockImplementation()!;
    const missing = { revision: 1, message: '请在系统设置中允许 Aura 使用辅助功能。' };
    invokeMock.mockImplementation((command: string) => {
      if (command === 'mark_ui_ready') receive?.({ payload: missing });
      if (command === 'get_settings_snapshot') {
        return Promise.resolve({
          config: {
            ...baseConfig, api_key: ready ? baseConfig.api_key : '',
            desktop: { ...defaultDesktop(), selection: 'instant' },
          },
          revision: 1,
          profiles: profileStore,
          runtime_status: ready ? readyStatus : { ...readyStatus, level: 'needs_setup', can_translate_now: false },
        });
      }
      return fallback(command);
    });
    render(Page);
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    expect(await screen.findByRole('heading', { name: ready ? '概览' : '服务连接' })).toBeInTheDocument();
    expect(screen.getByText(missing.message)).toBeInTheDocument();
    receive?.({ payload: missing });
    expect(screen.getAllByText(missing.message)).toHaveLength(1);
    if (ready) {
      await fireEvent.click(screen.getByRole('button', { name: '打开翻译' }));
      expect(invokeMock).toHaveBeenCalledWith('open_translation_editor');
    }
    receive?.({ payload: { revision: 2, message: null } });
    receive?.({ payload: missing });
    await waitFor(() => expect(screen.queryByText(missing.message)).toBeNull());
    expect(invokeMock).not.toHaveBeenCalledWith('translate_text', expect.anything());
  });

  it('listens for provider recovery before readiness and preserves that destination during settings load', async () => {
    windowLabel = 'settings';
    let receiveProviderRoute: ((event: { payload: boolean }) => void) | undefined;
    let completeProviderRegistration: (() => void) | undefined;
    listenMock.mockImplementation((event: string, listener: (event: { payload: boolean }) => void) => {
      if (event !== 'show-provider-settings') return Promise.resolve(() => {});
      receiveProviderRoute = listener;
      return new Promise<() => void>((resolve) => {
        completeProviderRegistration = () => resolve(() => {});
      });
    });
    const snapshot = { config: baseConfig, revision: 1, runtime_status: readyStatus, profiles: profileStore };
    let loadSnapshot: (() => void) | undefined;
    const initialSnapshot = new Promise<typeof snapshot>((resolve) => {
      loadSnapshot = () => resolve(snapshot);
    });
    const defaultInvoke = invokeMock.getMockImplementation();
    let failReturn = true;
    invokeMock.mockImplementation((command: string) => {
      if (command === 'get_settings_snapshot') return initialSnapshot;
      if (command === 'open_translation_editor' && failReturn) return Promise.reject(new Error('Draft unavailable'));
      return defaultInvoke?.(command);
    });

    render(Page);
    expect(await screen.findByText('正在加载设置…')).toBeInTheDocument();
    expect(completeProviderRegistration).toBeDefined();
    expect(invokeMock).not.toHaveBeenCalledWith('mark_ui_ready');

    completeProviderRegistration?.();
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    receiveProviderRoute?.({ payload: true });
    expect(await screen.findByRole('button', { name: '返回翻译' })).toBeEnabled();

    loadSnapshot?.();
    const modelInput = await screen.findByRole('combobox', { name: '模型' });
    expect(screen.getByTestId('settings-nav-provider')).toHaveAttribute('aria-pressed', 'true');

    await fireEvent.input(modelInput, { target: { value: 'unsaved-model' } });
    await fireEvent.click(screen.getByTestId('settings-nav-general'));
    receiveProviderRoute?.({ payload: true });
    expect(await screen.findByRole('combobox', { name: '模型' })).toHaveValue('unsaved-model');

    await fireEvent.click(screen.getByRole('button', { name: '返回翻译' }));
    expect(invokeMock).toHaveBeenCalledWith('open_translation_editor', { resumeExisting: true });
    expect(await screen.findByText('无法打开翻译窗口。')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '返回翻译' })).toBeEnabled();

    failReturn = false;
    await fireEvent.click(screen.getByRole('button', { name: '返回翻译' }));
    await waitFor(() => expect(screen.queryByRole('button', { name: '返回翻译' })).not.toBeInTheDocument());
    expect(screen.queryByText('无法打开翻译窗口。')).not.toBeInTheDocument();
    expect(screen.getByRole('combobox', { name: '模型' })).toHaveValue('unsaved-model');
    expect(invokeMock).not.toHaveBeenCalledWith('save_config', expect.anything());
  });

  it('applies saved desktop typography on the dashboard and in a later editor', async () => {
    const config = { ...baseConfig, desktop: { ...defaultDesktop(), face: 'serif', font: 24 } };
    const fallback = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation(async (command: string) => {
      if (command === 'get_settings_snapshot') return { ...await fallback(command), config };
      if (command === 'get_config') return config;
      if (command === 'get_translation_profiles') return profileStore;
      return fallback(command);
    });
    const root = document.documentElement;
    windowLabel = 'settings';
    const dashboard = render(Page);
    await waitFor(() => expect(root.style.getPropertyValue('--font-body')).toContain('SimSun'));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    dashboard.unmount();
    invokeMock.mockClear();
    root.style.removeProperty('--font-body');
    root.style.removeProperty('--aura-translation-size');

    windowLabel = 'translation';
    render(Page);
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    expect(root.style.getPropertyValue('--font-body')).toContain('SimSun');
    expect(root.style.getPropertyValue('--aura-translation-size')).toBe('24px');
    expect(invokeMock).not.toHaveBeenCalledWith('translate_text', expect.anything());
  });

  it('closes the settings window without waiting for placement persistence', async () => {
    windowLabel = 'settings';
    outerPositionMock.mockReturnValue(new Promise(() => {}));

    render(Page);

    await fireEvent.click(await screen.findByRole('button', { name: '关闭设置' }));

    expect(closeMock).toHaveBeenCalledTimes(1);
  });

  it('closes the settings window even when placement persistence fails', async () => {
    windowLabel = 'settings';
    outerPositionMock.mockRejectedValue(new Error('placement failed'));

    render(Page);

    await fireEvent.click(await screen.findByRole('button', { name: '关闭设置' }));

    expect(closeMock).toHaveBeenCalledTimes(1);
  });

  it('uses the same non-blocking close path for Escape in the settings window', async () => {
    windowLabel = 'settings';
    outerPositionMock.mockReturnValue(new Promise(() => {}));

    render(Page);

    await screen.findByTestId('settings-workspace');
    await fireEvent.keyDown(window, { key: 'Escape' });

    expect(closeMock).toHaveBeenCalledTimes(1);
  });
});
