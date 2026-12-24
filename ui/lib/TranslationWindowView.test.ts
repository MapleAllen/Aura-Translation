import { replayDestination } from './translationHistory';
import { fireEvent, render, screen } from '@testing-library/svelte';
import { tick } from 'svelte';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import TranslationWindowView from './TranslationWindowView.svelte';
import { defaultDesktop, defaultRecipe, type AppConfig } from './appConfig';

const invokeMock = vi.fn();
const listenMock = vi.fn();
const closeRequestedMock = vi.fn();
const isVisibleMock = vi.fn();

type Listener = { event: string; handler: (payload: unknown) => void };

let registered: Listener[] = [];

vi.mock('@tauri-apps/api/core', () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

/**
 * Delivers a payload to a registered listener.
 *
 * The listener callbacks read `event.payload` from the Tauri event envelope.
 */
function emit(event: string, payload?: unknown) {
  for (const entry of registered) {
    if (entry.event === event) entry.handler({ payload });
  }
}

function triggerClipboardTranslation(text: string, dispatchId: number) {
  emit('trigger-translate', { text, dispatch_id: dispatchId });
}

function triggerAutomaticTranslation(text: string, dispatchId: number) {
  emit('trigger-translate', { text, dispatch_id: dispatchId, automatic: true });
}

vi.mock('@tauri-apps/api/event', () => ({
  listen: (...args: unknown[]) => listenMock(...args),
}));

vi.mock('@tauri-apps/api/window', () => ({
  currentMonitor: async () => null,
  getCurrentWindow: () => ({
    label: 'translation',
    isVisible: () => isVisibleMock(),
    onCloseRequested: (...args: unknown[]) => closeRequestedMock(...args),
    onMoved: vi.fn().mockResolvedValue(() => {}),
    onResized: vi.fn().mockResolvedValue(() => {}),
    outerPosition: vi.fn().mockResolvedValue({ x: 0, y: 0 }),
    outerSize: vi.fn().mockResolvedValue({ width: 392, height: 200 }),
    scaleFactor: vi.fn().mockResolvedValue(1),
    setSize: vi.fn(),
    innerSize: vi.fn().mockResolvedValue({ width: 392, height: 200 }),
    startResizeDragging: vi.fn(),
  }),
  LogicalSize: class LogicalSize {
    constructor(
      public width: number,
      public height: number,
    ) {}
  },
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
  available_models: ['deepseek-chat'],
  settings_window_placement: null,
  pinned_translation_placement: null,
  setup_completed: true,
  notifications_enabled: true,
};

const profileStore = {
  active_profile_id: 'default',
  profiles: [
    {
      id: 'default',
      name: '默认',
      api_key: 'sk-test',
      api_key_storage: 'system',
      model: 'deepseek-chat',
      source_lang: 'auto',
      target_lang: 'Chinese',
      provider: 'deepseek',
      api_base_url: 'https://api.deepseek.com',
      available_models: ['deepseek-chat'],
    },
    {
      id: 'work',
      name: '工作',
      api_key: 'sk-work',
      api_key_storage: 'system',
      model: 'deepseek-reasoner',
      source_lang: 'auto',
      target_lang: 'English',
      provider: 'deepseek',
      api_base_url: 'https://api.deepseek.com',
      available_models: ['deepseek-reasoner'],
    },
  ],
};

const recentEntry = {
  id: 'recent-1',
  source_text: 'Hello world',
  translated_text: '你好，世界',
  error_message: null,
  source_lang: 'English',
  target_lang: 'Chinese',
  provider: 'deepseek',
  model: 'deepseek-chat',
  api_base_url: 'https://api.deepseek.com',
  profile_id: 'default',
  usage: null,
  status: 'success',
  created_at_ms: Date.UTC(2026, 0, 1, 12, 0, 0),
};

describe('translation window empty entry', () => {
  let activeConfig: AppConfig;

  beforeEach(() => {
    registered = [];
    invokeMock.mockReset();
    listenMock.mockReset();
    activeConfig = baseConfig as AppConfig;
    closeRequestedMock.mockReset().mockResolvedValue(() => {});
    isVisibleMock.mockReset().mockResolvedValue(true);

    invokeMock.mockImplementation((command: string) => {
      switch (command) {
        case 'respond_to_exit':
          return Promise.resolve();
        case 'get_config':
          return Promise.resolve(activeConfig);
        case 'get_translation_profiles':
          return Promise.resolve(profileStore);
        case 'activate_translation_profile':
          activeConfig = {
            ...baseConfig,
            active_profile_id: 'work',
            model: 'deepseek-reasoner',
            target_lang: 'English',
          } as AppConfig;
          return Promise.resolve({ ...profileStore, active_profile_id: 'work' });
        case 'get_translation_history':
          return Promise.resolve([recentEntry]);
        case 'mark_ui_ready':
        case 'set_automatic_clipboard_blocked':
          return Promise.resolve(undefined);
        case 'translate_text':
        case 'cancel_translate':
          return Promise.resolve(undefined);
        case 'copy_result_to_clipboard':
        case 'copy_translation_history_entry':
        case 'replay_translation_history_entry':
          return Promise.resolve(undefined);
        default:
          return Promise.reject(new Error(`unmocked command in test: ${command}`));
      }
    });

    listenMock.mockImplementation((event: string, handler: (payload: unknown) => void, options?: {target: unknown}) => {
      if (/^(automatic-|translation-)/.test(event)) {
        expect(options?.target).toEqual({kind: 'WebviewWindow', label: 'translation'});
      }
      registered.push({ event, handler });
      return Promise.resolve(() => {});
    });
  });

  it.each(['success', 'failure'])('keeps newer preferences across a late startup read (%s)', async (outcome) => {
    let subscribedAtRead = false;
    let release!: () => void;
    const initial = new Promise<AppConfig>((resolve, reject) => {
      release = () => outcome === 'success' ? resolve(activeConfig) : reject(new Error('superseded'));
    });
    const fallback = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation((command: string) => {
      if (command !== 'get_config') return fallback(command);
      subscribedAtRead = registered.some(entry => entry.event === 'config-updated');
      return initial;
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('get_config'));
    expect(subscribedAtRead).toBe(true);
    expect(invokeMock).not.toHaveBeenCalledWith('mark_ui_ready');
    emit('config-updated', { ...activeConfig, desktop: { ...defaultDesktop(), face: 'serif', font: 21 } });
    release();
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    expect(screen.queryByRole('alert')).toBeNull();
    expect(document.documentElement.style.getPropertyValue('--font-body')).toContain('SimSun');
    expect(document.documentElement.style.getPropertyValue('--aura-translation-size')).toBe('21px');
  });

  it('does not signal readiness if the window closes during the initial settings read', async () => {
    let release!: (config: AppConfig) => void;
    const initial = new Promise<AppConfig>(resolve => { release = resolve; });
    const fallback = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation((command: string) => command === 'get_config' ? initial : fallback(command));
    const view = render(TranslationWindowView);
    await vi.waitFor(() => expect(closeRequestedMock).toHaveBeenCalled());
    view.unmount();
    release(activeConfig);
    await new Promise(resolve => setTimeout(resolve, 0));
    expect(invokeMock).not.toHaveBeenCalledWith('mark_ui_ready');
  });

  it('restores saved typography and restyles an edited result without replacing the draft', async () => {
    activeConfig = { ...activeConfig, desktop: { ...defaultDesktop(), face: 'serif', font: 22 } };
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    const root = document.documentElement;
    expect(root.style.getPropertyValue('--font-body')).toContain('SimSun');
    expect(root.style.getPropertyValue('--aura-translation-size')).toBe('22px');
    triggerClipboardTranslation('Example', 1);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('translate_text', expect.anything()));
    const request_id = invokeMock.mock.calls.find(([name]) => name === 'translate_text')![1].requestId;
    emit('translation-chunk', { request_id, content: '示例' });
    emit('translation-done', { request_id });
    const source = screen.getByRole('textbox', { name: '原文' });
    await fireEvent.input(source, { target: { value: 'Unsent edit' } });
    const result = screen.getByTestId('translation-output');
    emit('config-updated', { ...activeConfig, desktop: { ...defaultDesktop(), face: 'mono', font: 15 } });
    await tick();
    expect(root.style.getPropertyValue('--font-body')).toContain('Consolas');
    expect(root.style.getPropertyValue('--aura-translation-size')).toBe('15px');
    expect(source).toHaveValue('Unsent edit');
    expect(screen.getByTestId('translation-output')).toBe(result);
    expect(result).toHaveTextContent('示例');
    expect(invokeMock.mock.calls.filter(([name]) => name === 'translate_text')).toHaveLength(1);
    expect(invokeMock).not.toHaveBeenCalledWith('copy_result_to_clipboard', expect.anything());
  });

  it('focuses an empty editor on first recall and keeps the typed draft on later recalls', async () => {
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));

    emit('show-existing-translation');

    const textarea = await screen.findByRole('textbox', { name: '原文' });
    expect(textarea).toHaveValue('');
    await vi.waitFor(() => expect(textarea).toHaveFocus());

    const draft = 'Unsent first line.\n\nUnsent second paragraph. ';
    await fireEvent.input(textarea, { target: { value: draft } });
    emit('translation-soft-collapsed');
    await tick();
    textarea.blur();
    emit('show-existing-translation');

    await vi.waitFor(() => expect(textarea).toHaveFocus());
    expect(textarea).toHaveValue(draft);
    expect(invokeMock.mock.calls.some(([command]) => command === 'translate_text')).toBe(false);
  });

  it.each(['button', 'Escape', 'native cancel'])('protects an unsent draft on exit via %s', async (method) => {
    const hidden = method === 'button';
    activeConfig = { ...activeConfig, window_pinned: true };
    const { container } = render(TranslationWindowView);
    const replayDialog = document.createElement('dialog');
    replayDialog.setAttribute('aria-label', '历史重译');
    container.prepend(replayDialog);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    emit('show-existing-translation');
    const editor = await screen.findByRole('textbox', { name: '原文' });
    await fireEvent.input(editor, { target: { value: 'fixture-unsent' } });
    const dialog = container.querySelector<HTMLDialogElement>('dialog[aria-labelledby="exit-title"]')!;
    Object.assign(dialog, {
      showModal() { dialog.open = true; },
      close() { dialog.open = false; },
    });
    if (hidden) {
      emit('translation-soft-collapsed');
      editor.blur();
    }
    expect(screen.queryByRole('dialog')).toBeNull();
    emit('translation-exit-requested', 11);
    await tick();
    expect(invokeMock).toHaveBeenCalledWith('respond_to_exit', { requestId: 11, decision: 'prompt' });
    expect(screen.getByRole('dialog', { name: /未提交的原文/ })).toBe(dialog);
    if (hidden) {
      await fireEvent.click(screen.getByRole('button', { name: '取消退出' }));
    } else {
      if (method === 'native cancel') {
        dialog.addEventListener('keydown', (event) => event.stopPropagation(), { once: true });
      }
      const escape = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
      await fireEvent(dialog, escape);
      if (!escape.defaultPrevented) {
        await fireEvent(dialog, new Event('cancel', { cancelable: true }));
      }
    }
    expect(replayDialog.open).toBe(false);
    const commands = invokeMock.mock.calls.map(([command]) => command);
    expect(commands).not.toContain('dismiss_translation_window');
    expect(commands).not.toContain('hide_translation_on_blur');
    expect(invokeMock).not.toHaveBeenCalledWith('set_window_pinned', expect.anything());
    expect(invokeMock).toHaveBeenCalledWith('respond_to_exit', { requestId: 11, decision: 'cancel' });
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(editor).toHaveValue('fixture-unsent');
    expect(editor).toHaveFocus();
    await fireEvent.input(editor, { target: { value: 'fixture-continued' } });
    emit('translation-exit-requested', 12);
    await tick();
    await fireEvent.click(screen.getByRole('button', { name: '放弃草稿并退出' }));
    const responses = invokeMock.mock.calls.filter(([name]) => name === 'respond_to_exit');
    expect(responses.map(([, args]) => args)).toEqual([
      { requestId: 11, decision: 'prompt' },
      { requestId: 11, decision: 'cancel' },
      { requestId: 12, decision: 'prompt' },
      { requestId: 12, decision: 'exit' },
    ]);
  });

  it('allows exit without prompting when an empty editor has focus', async () => {
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    emit('show-existing-translation');
    await tick();
    emit('translation-exit-requested', 19);
    await tick();
    expect(invokeMock).toHaveBeenCalledWith('respond_to_exit', { requestId: 19, decision: 'exit' });
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('blocks a late automatic trigger before the visible blank editor publishes protection', async () => {
    invokeMock.mockImplementation(async (command: string) => {
      if (command === 'get_config') return baseConfig;
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    const configReads = invokeMock.mock.calls.filter(([command]) => command === 'get_config').length;
    emit('show-empty-translation');
    triggerAutomaticTranslation('Copied from another app.', 13);
    expect(invokeMock).toHaveBeenCalledWith('release_request_reservation', { dispatchId: 13 });

    const editor = await screen.findByRole('textbox', { name: '原文' });
    await vi.waitFor(() => expect(editor).toHaveFocus());
    editor.blur();
    emit('window-blur', 1);
    triggerAutomaticTranslation('A second copy while the editor is visible.', 14);
    expect(invokeMock).toHaveBeenCalledWith('release_request_reservation', { dispatchId: 14 });
    expect(editor).toHaveValue('');
    expect(invokeMock.mock.calls.filter(([command]) => command === 'get_config')).toHaveLength(configReads);
    expect(invokeMock).not.toHaveBeenCalledWith('translate_text', expect.anything());
    expect(invokeMock).not.toHaveBeenCalledWith('cancel_translate', expect.anything());

    await fireEvent.input(editor, { target: { value: 'Temporary edit' } });
    await fireEvent.input(editor, { target: { value: '' } });
    emit('translation-soft-collapsed');
    await tick();
    expect(invokeMock).toHaveBeenCalledWith('set_automatic_clipboard_blocked', { blocked: false, revision: 2 });
    expect(editor).not.toHaveFocus();

    emit('show-existing-translation');
    await vi.waitFor(() => expect(editor).toHaveFocus());
    await vi.waitFor(() => expect(invokeMock.mock.calls.filter(([command]) => command === 'set_automatic_clipboard_blocked')).toEqual([
      ['set_automatic_clipboard_blocked', { blocked: true, revision: 1 }],
      ['set_automatic_clipboard_blocked', { blocked: false, revision: 2 }],
      ['set_automatic_clipboard_blocked', { blocked: true, revision: 3 }],
    ]));
    expect(editor).toHaveValue('');
    expect(isVisibleMock).not.toHaveBeenCalled();
  });

  it('preserves ordinary result actions over soft collapse and recall without querying visibility', async () => {
    let requestId = 0;
    invokeMock.mockImplementation(async (command: string, request?: { requestId: number }) => {
      if (command === 'get_config') return baseConfig;
      if (command === 'translate_text' && request) requestId = request.requestId;
      if (command === 'start_new_translation') emit('show-empty-translation', { preserve_position: true });
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    triggerClipboardTranslation('Keep this result across recalls.', 1);
    await vi.waitFor(() => expect(requestId).toBeGreaterThan(0));
    emit('translation-chunk', { request_id: requestId, content: '可反复召回的译文。' });
    emit('translation-done', { request_id: requestId });
    const newTranslationButton = await screen.findByRole('button', { name: '新翻译' });

    for (let cycle = 0; cycle < 2; cycle += 1) {
      emit('translation-soft-collapsed');
      await tick();
      expect(screen.getByRole('button', { name: '新翻译' })).toBe(newTranslationButton);
      const hiddenShortcut = new KeyboardEvent('keydown', {
        key: 'n', ctrlKey: true, bubbles: true, cancelable: true,
      });
      await fireEvent(window, hiddenShortcut);
      await fireEvent.click(newTranslationButton);
      expect(hiddenShortcut.defaultPrevented).toBe(false);
      expect(invokeMock).not.toHaveBeenCalledWith('start_new_translation');
      emit('show-existing-translation');
      expect(screen.getByRole('button', { name: '新翻译' })).toBe(newTranslationButton);
      expect(screen.getByTestId('translation-output')).toHaveTextContent('可反复召回的译文。');
    }
    expect(isVisibleMock).not.toHaveBeenCalled();
    expect(invokeMock).not.toHaveBeenCalledWith('cancel_translate', expect.anything());
    expect(invokeMock.mock.calls.filter(([command]) => command === 'translate_text')).toHaveLength(1);
    await fireEvent.click(newTranslationButton);
    expect(invokeMock.mock.calls.filter(([command]) => command === 'start_new_translation')).toHaveLength(1);
    expect(await screen.findByRole('textbox', { name: '原文' })).toHaveValue('');
  });

  it('keeps an unsent comparison edit both visible and hidden when automatic clipboard events arrive', async () => {
    let requestId = 0;
    invokeMock.mockImplementation(async (command: string, request?: { requestId: number }) => {
      if (command === 'get_config') return baseConfig;
      if (command === 'translate_text' && request) requestId = request.requestId;
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    triggerClipboardTranslation('The source of the old result.', 1);
    await vi.waitFor(() => expect(requestId).toBeGreaterThan(0));
    emit('translation-chunk', { request_id: requestId, content: '现有译文。' });
    emit('translation-done', { request_id: requestId });
    const editor = screen.getByRole('textbox', { name: '原文' });
    await fireEvent.input(editor, { target: { value: 'Keep this unsent edit.' } });
    expect(screen.getByRole('textbox', { name: '原文' })).toBeInTheDocument();

    triggerAutomaticTranslation('Skip while editing.', 15);
    await fireEvent.click(screen.getByRole('button', { name: '关闭翻译窗' }));
    triggerAutomaticTranslation('Skip while the window is hidden.', 16);
    expect(invokeMock).toHaveBeenCalledWith('release_request_reservation', { dispatchId: 15 });
    expect(invokeMock).toHaveBeenCalledWith('release_request_reservation', { dispatchId: 16 });
    expect(invokeMock.mock.calls.filter(([command]) => command === 'translate_text')).toHaveLength(1);
    expect(invokeMock).not.toHaveBeenCalledWith('cancel_translate', expect.anything());

    emit('show-existing-translation');
    expect(await screen.findByRole('textbox', { name: '原文' })).toHaveValue('Keep this unsent edit.');
  });

  it('restores a dirty comparison draft, selection and scroll across soft collapse', async () => {
    let requestId = 0;
    invokeMock.mockImplementation(async (command: string, request?: { requestId: number }) => {
      if (command === 'get_config') return baseConfig;
      if (command === 'translate_text' && request) requestId = request.requestId;
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    triggerClipboardTranslation('The original source.', 1);
    await vi.waitFor(() => expect(requestId).toBeGreaterThan(0));
    emit('translation-chunk', { request_id: requestId, content: '原本的译文。' });
    emit('translation-done', { request_id: requestId });

    const editor = screen.getByRole<HTMLTextAreaElement>('textbox', { name: '原文' });
    const draft = Array.from({ length: 60 }, (_, index) => `Draft line ${index + 1}.`).join('\n');
    await fireEvent.input(editor, { target: { value: draft } });
    editor.setSelectionRange(320, 342, 'backward');
    editor.scrollTop = 418;
    emit('translation-soft-collapsed');
    emit('show-existing-translation');
    const resumed = await screen.findByRole<HTMLTextAreaElement>('textbox', { name: '原文' });
    await vi.waitFor(() => expect(resumed).toHaveFocus());
    expect(resumed).toHaveValue(draft);
    expect([resumed.selectionStart, resumed.selectionEnd, resumed.selectionDirection, resumed.scrollTop])
      .toEqual([320, 342, 'backward', 418]);
    expect(screen.getByRole('button', { name: '复制上次译文' })).toBeInTheDocument();
    expect(invokeMock.mock.calls.filter(([command]) => command === 'translate_text')).toHaveLength(1);
  });

  it.each(['hotkey', 'history'])('protects a deliberate %s stream while newer automatic requests can replace older ones', async (origin) => {
    const requests: { text: string; requestId: number }[] = [];
    invokeMock.mockImplementation(async (command: string, request?: (typeof requests)[number]) => {
      if (command === 'get_config') return baseConfig;
      if (command === 'translate_text' && request) requests.push(request);
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    if (origin === 'history') {
      emit('trigger-translate', {
        text: 'Translate this deliberately.', dispatch_id: 1,
        approved_current: replayDestination(activeConfig), original_config: baseConfig,
      });
    } else {
      triggerClipboardTranslation('Translate this deliberately.', 1);
    }
    await vi.waitFor(() => expect(requests).toHaveLength(1));
    expect(screen.getByRole('textbox', { name: '原文' })).toBeInTheDocument();
    emit('translation-chunk', { request_id: requests[0].requestId, content: '主动' });
    triggerAutomaticTranslation('Do not replace the deliberate stream.', 2);
    expect(invokeMock).toHaveBeenCalledWith('release_request_reservation', { dispatchId: 2 });
    expect(invokeMock).not.toHaveBeenCalledWith('cancel_translate', expect.anything());
    expect(await screen.findByText('主动')).toBeInTheDocument();
    emit('translation-done', { request_id: requests[0].requestId });
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('set_automatic_clipboard_blocked', {
      blocked: false, revision: 2,
    }));

    triggerAutomaticTranslation('The first automatic source.', 3);
    await vi.waitFor(() => expect(requests).toHaveLength(2));
    triggerAutomaticTranslation('The newer automatic source.', 4);
    await vi.waitFor(() => expect(requests).toHaveLength(3));
    expect(requests.map(({ text }) => text)).toEqual([
      'Translate this deliberately.', 'The first automatic source.', 'The newer automatic source.',
    ]);
    expect(invokeMock).toHaveBeenCalledWith('cancel_translate', { requestId: requests[1].requestId });
    expect(invokeMock.mock.calls.filter(([command]) => command === 'set_automatic_clipboard_blocked')).toHaveLength(2);
  });

  it('does not leave personal automatic translation blocked by a hidden cached guest example', async () => {
    invokeMock.mockImplementation(async (command: string) => {
      if (command === 'get_config') return baseConfig;
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    emit('show-guest-trial', { available: true, max_characters: 500 });
    expect(await screen.findByTestId('guest-trial-title')).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: '关闭翻译窗' }));
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('set_automatic_clipboard_blocked', {
      blocked: false, revision: 2,
    }));
    triggerAutomaticTranslation('Resume personal translation.', 5);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('translate_text', expect.objectContaining({
      text: 'Resume personal translation.', dispatchId: 5,
    })));
  });

  async function renderResultForEscape(pinned: boolean) {
    activeConfig = { ...activeConfig, window_pinned: pinned };
    const fallback = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation(async (command: string) => {
      if (command === 'set_window_pinned' || command === 'dismiss_translation_window') return;
      return fallback(command);
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    triggerClipboardTranslation('Example.', 1);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('translate_text', expect.anything()));
    const first = invokeMock.mock.calls.find(([cmd]) => cmd === 'translate_text')![1];
    emit('translation-chunk', { request_id: first.requestId, content: '示例。' });
    emit('translation-done', { request_id: first.requestId });
    await tick();
  }

  it.each([
    ['近期翻译', 'recent-translation-list', false],
    ['近期翻译', 'recent-translation-list', true],
    ['翻译详情', 'popup-context-details', true],
  ] as const)('closes only %s on the first Escape (%s, pinned: %s)', async (name, panel, pinned) => {
    await renderResultForEscape(pinned);
    await fireEvent.click(await screen.findByRole('button', { name }));
    expect(await screen.findByTestId(panel)).toBeInTheDocument();

    const escape = { key: 'Escape' };
    await fireEvent.keyDown(window, { ...escape, isComposing: true });
    expect(screen.getByTestId(panel)).toBeInTheDocument();
    await fireEvent.keyDown(window, escape);
    expect(screen.queryByTestId(panel)).toBeNull();
    expect(invokeMock).not.toHaveBeenCalledWith('set_window_pinned', expect.anything());
    expect(invokeMock).not.toHaveBeenCalledWith('dismiss_translation_window');
    expect(screen.getByRole('button', { name: pinned ? '取消固定' : '固定' })).toBeEnabled();

    const editor = screen.getByRole('textbox', { name: '原文' });
    await fireEvent.keyDown(editor, { ...escape, repeat: true });
    await fireEvent.keyDown(editor, { ...escape, isComposing: true });
    expect(invokeMock).not.toHaveBeenCalledWith('dismiss_translation_window');
    await fireEvent.keyDown(editor, escape);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('dismiss_translation_window'));
    expect(invokeMock.mock.calls.filter(([cmd]) => cmd === 'dismiss_translation_window')).toHaveLength(1);
    expect(invokeMock.mock.calls.filter(([cmd]) => cmd === 'set_window_pinned')).toEqual(
      pinned ? [['set_window_pinned', { pinned: false }]] : [],
    );
  });

  it.each(['近期翻译', '翻译详情', '原文'])('leaves Escape to a native dialog over %s', async (underneath) => {
    await renderResultForEscape(true);
    const toggle = underneath === '原文' ? null : screen.getByRole('button', { name: underneath });
    if (toggle) await fireEvent.click(toggle);

    const dialog = document.createElement('dialog');
    const confirm = document.createElement('button');
    dialog.append(confirm);
    document.body.append(dialog);
    dialog.open = true;
    try {
      const escape = new KeyboardEvent('keydown', { key: 'Escape', cancelable: true, bubbles: true });
      await fireEvent(confirm, escape);
      expect(escape.defaultPrevented).toBe(false);
      if (toggle) expect(toggle).toHaveAttribute('aria-expanded', 'true');
      expect(screen.getByTestId('translation-output')).toHaveTextContent('示例。');
      expect(invokeMock).not.toHaveBeenCalledWith('set_window_pinned', expect.anything());
      expect(invokeMock).not.toHaveBeenCalledWith('dismiss_translation_window');
    } finally {
      dialog.remove();
    }
  });

  it('changes only the window pin and applies Escape after an in-flight pin', async () => {
    let finishPin!: () => void;
    const pendingPin = new Promise<void>((resolve) => { finishPin = resolve; });
    invokeMock.mockImplementation(async (command: string, payload?: { pinned?: boolean }) => {
      if (command === 'get_config') return baseConfig;
      if (command === 'set_window_pinned' && payload?.pinned) await pendingPin;
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    emit('show-empty-translation');

    await fireEvent.click(await screen.findByRole('button', { name: '固定' }));
    expect(invokeMock).toHaveBeenCalledWith('set_window_pinned', { pinned: true });
    const editor = screen.getByRole('textbox', { name: '原文' });
    await fireEvent.keyDown(editor, { key: 'Escape' });
    expect(invokeMock).not.toHaveBeenCalledWith('dismiss_translation_window');

    finishPin();
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('dismiss_translation_window'));
    expect(invokeMock.mock.calls.filter(([command]) => command === 'set_window_pinned')).toEqual([
      ['set_window_pinned', { pinned: true }],
      ['set_window_pinned', { pinned: false }],
    ]);
    expect(invokeMock).not.toHaveBeenCalledWith('save_config', expect.anything());
  });

  it('leaves details open under the recent list and respects an already handled Escape', async () => {
    await renderResultForEscape(false);
    await fireEvent.click(await screen.findByRole('button', { name: '翻译详情' }));
    await fireEvent.click(screen.getByRole('button', { name: '近期翻译' }));
    const handled = new KeyboardEvent('keydown', { key: 'Escape', cancelable: true });
    handled.preventDefault();
    await fireEvent(window, handled);
    expect(screen.getByTestId('recent-translation-list')).toBeInTheDocument();
    await fireEvent.keyDown(window, { key: 'Escape' });
    expect(screen.queryByTestId('recent-translation-list')).toBeNull();
    expect(screen.getByTestId('popup-context-details')).toBeInTheDocument();
    await fireEvent.keyDown(window, { key: 'Escape' });
    expect(screen.queryByTestId('popup-context-details')).toBeNull();
    expect(invokeMock).not.toHaveBeenCalledWith('dismiss_translation_window');
  });

  it('focuses the empty editor and keeps it open after a failed translation', async () => {
    render(TranslationWindowView);
    await screen.findByTestId('popup-status-bar');
    await vi.waitFor(() => {
      expect(registered.some((entry) => entry.event === 'show-empty-translation')).toBe(true);
    });

    emit('show-empty-translation');

    const textarea = await screen.findByPlaceholderText('输入或粘贴原文…');
    await vi.waitFor(() => expect(textarea).toHaveFocus());
    const source = '  Hello world\n\n  ';
    await fireEvent.input(textarea, { target: { value: source } });

    // No api key in this fixture, so the request fails before it is dispatched.
    invokeMock.mockImplementation((command: string) => {
      if (command === 'get_config') return Promise.resolve({ ...baseConfig, api_key: '' });
      return Promise.resolve(undefined);
    });

    await fireEvent.click(screen.getByRole('button', { name: '翻译' }));

    // The composer must survive, otherwise the user has no way to correct the input.
    expect(await screen.findByPlaceholderText('输入或粘贴原文…')).toHaveValue(source);
    expect(await screen.findByRole('button', { name: '服务设置' })).toBeEnabled();
  });
  it('pastes from the focused desktop clipboard on Wayland', async () => {
    invokeMock.mockImplementation((command: string) => {
      if (command === 'get_config') return Promise.resolve(baseConfig);
      if (command === 'get_system_capabilities') {
        return Promise.resolve({
          aura_mode: 'unsupported',
          global_shortcut: 'unsupported',
          manual_translation_in_settings: true,
        });
      }
      if (command === 'read_translation_clipboard') return Promise.resolve('Hello');
      return Promise.resolve(undefined);
    });

    render(TranslationWindowView);
    await vi.waitFor(() => {
      expect(registered.some((entry) => entry.event === 'show-empty-translation')).toBe(true);
    });
    emit('show-empty-translation');

    const editor = await screen.findByPlaceholderText<HTMLTextAreaElement>('输入或粘贴原文…');
    await fireEvent.input(editor, { target: { value: 'Old world' } });
    editor.setSelectionRange(0, 3);
    await fireEvent.click(await screen.findByRole('button', { name: '粘贴原文' }));

    await vi.waitFor(() => expect(editor).toHaveValue('Hello world'));
    expect(invokeMock).toHaveBeenCalledWith('read_translation_clipboard');
  });

  it('releases the backend reservation when it abandons a trigger', async () => {
    // A successful emit only proves the event reached the webview. If this window cannot load a
    // configuration it never calls translate_text, so the reservation the backend took before
    // emitting has to be handed back; otherwise the next press for the same text collapses.
    render(TranslationWindowView);
    await screen.findByTestId('popup-status-bar');
    await vi.waitFor(() => {
      expect(registered.some((entry) => entry.event === 'trigger-translate')).toBe(true);
    });

    invokeMock.mockImplementation((command: string) => {
      if (command === 'get_config') return Promise.reject(new Error('config unreadable'));
      return Promise.resolve(undefined);
    });

    triggerClipboardTranslation('Hello world', 1);

    await vi.waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('release_request_reservation', {
        dispatchId: 1,
      });
    });

    // And it must not have dispatched a translation.
    expect(invokeMock).not.toHaveBeenCalledWith('translate_text', expect.anything());
  });

  it('clears the previous clipboard result while preparing a new source and configuration', async () => {
    const delayedConfig: { release?: () => void } = {};
    let holdConfig = false;
    let requestId = 0;
    invokeMock.mockImplementation((command: string, args?: { requestId: number }) => {
      if (command === 'get_config') {
        if (holdConfig) {
          return new Promise<typeof baseConfig>((resolve) => {
            delayedConfig.release = () => resolve(baseConfig);
          });
        }
        return Promise.resolve(baseConfig);
      }
      if (command === 'translate_text' && args) requestId = args.requestId;
      return Promise.resolve(undefined);
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    triggerClipboardTranslation('Old source.', 1);
    await vi.waitFor(() => expect(requestId).toBeGreaterThan(0));
    emit('translation-chunk', { request_id: requestId, content: '旧译文。' });
    emit('translation-done', { request_id: requestId });
    expect(await screen.findByRole('button', { name: '复制译文' })).toBeInTheDocument();

    holdConfig = true;
    triggerClipboardTranslation('A different clipboard source.', 2);
    expect(await screen.findByTestId('popup-loading-state')).toBeInTheDocument();
    expect(screen.queryByText('旧译文。')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '复制译文' })).not.toBeInTheDocument();
    expect(invokeMock.mock.calls.filter(([command]) => command === 'translate_text')).toHaveLength(1);

    delayedConfig.release?.();
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith(
      'translate_text', expect.objectContaining({ text: 'A different clipboard source.', dispatchId: 2 }),
    ));
  });

  it('releases only the superseded dispatches when the same clipboard text returns', async () => {
    const resolveConfig: Array<(config: typeof baseConfig) => void> = [];
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    invokeMock.mockImplementation((command: string) => {
      if (command !== 'get_config') return Promise.resolve(undefined);
      return new Promise<typeof baseConfig>((resolve) => {
        resolveConfig.push(resolve);
      });
    });

    triggerClipboardTranslation('First source.', 1);
    triggerClipboardTranslation('Different source.', 2);
    triggerClipboardTranslation('First source.', 3);
    expect(resolveConfig).toHaveLength(3);
    expect(invokeMock.mock.calls.filter(([command]) => command === 'release_request_reservation')).toEqual([
      ['release_request_reservation', { dispatchId: 1 }],
      ['release_request_reservation', { dispatchId: 2 }],
    ]);

    resolveConfig[2](baseConfig);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith(
      'translate_text', expect.objectContaining({ text: 'First source.', dispatchId: 3 }),
    ));
    resolveConfig[0]({ ...baseConfig, window_pinned: true });
    resolveConfig[1]({ ...baseConfig, window_pinned: true });
    await tick();
    expect(invokeMock.mock.calls.filter(([command]) => command === 'translate_text')).toHaveLength(1);
    expect(invokeMock).not.toHaveBeenCalledWith('release_request_reservation', { dispatchId: 3 });
    expect(screen.getByRole('button', { name: '固定' })).toBeInTheDocument();
  });

  it('releases an awaiting clipboard dispatch as soon as the window closes', async () => {
    let releaseConfig: ((config: typeof baseConfig) => void) | undefined;
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    invokeMock.mockImplementation((command: string) => {
      if (command !== 'get_config') return Promise.resolve(undefined);
      return new Promise<typeof baseConfig>((resolve) => {
        releaseConfig = resolve;
      });
    });

    triggerClipboardTranslation('Source still waiting for its configuration.', 3);
    expect(await screen.findByTestId('popup-loading-state')).toBeInTheDocument();
    await closeRequestedMock.mock.calls[0][0]({ preventDefault: vi.fn() });
    expect(invokeMock).toHaveBeenCalledWith('release_request_reservation', { dispatchId: 3 });
    expect(invokeMock).toHaveBeenCalledWith('dismiss_translation_window');

    releaseConfig?.(baseConfig);
    emit('show-existing-translation');
    expect(await screen.findByRole('textbox', { name: '原文' })).toHaveValue(
      'Source still waiting for its configuration.',
    );
    expect(invokeMock).not.toHaveBeenCalledWith('translate_text', expect.anything());
  });

  it('starts a blank personal translation from a result by button only and preserves unsent edits', async () => {
    const submissions: string[] = [];
    let activeRequestId = 0;
    invokeMock.mockImplementation(async (command: string, payload?: { text: string; requestId: number }) => {
      if (command === 'get_config') return baseConfig;
      if (command === 'start_new_translation') emit('show-empty-translation', { preserve_position: true });
      if (command === 'translate_text' && payload) {
        submissions.push(payload.text);
        activeRequestId = payload.requestId;
      }
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    emit('show-empty-translation');

    async function translate(source: string, result: string) {
      const editor = await screen.findByRole('textbox', { name: '原文' });
      await fireEvent.input(editor, { target: { value: source } });
      await fireEvent.keyDown(editor, { key: 'Enter', ctrlKey: true });
      emit('translation-chunk', { request_id: activeRequestId, content: result });
      emit('translation-done', { request_id: activeRequestId });
      expect(await screen.findByText(result)).toBeInTheDocument();
    }

    await translate('First passage.', '第一段。');
    const edited = await screen.findByRole('textbox', { name: '原文' });
    await fireEvent.input(edited, { target: { value: 'An unsent edit.' } });
    const decline = vi.spyOn(window, 'confirm').mockReturnValue(false);
    await fireEvent.click(screen.getByRole('button', { name: '新翻译' }));
    expect(decline).toHaveBeenCalledOnce();
    decline.mockRestore();
    await fireEvent.keyDown(window, { key: 'n', ctrlKey: true });
    expect(invokeMock).not.toHaveBeenCalledWith('start_new_translation');
    expect(await screen.findByRole('textbox', { name: '原文' })).toHaveValue('An unsent edit.');
    await fireEvent.click(screen.getByRole('button', { name: '还原' }));

    await fireEvent.click(screen.getByRole('button', { name: '新翻译' }));
    const blank = await screen.findByRole('textbox', { name: '原文' });
    expect(blank).toHaveValue('');
    await vi.waitFor(() => expect(blank).toHaveFocus());
    expect(screen.queryByText('第一段。')).not.toBeInTheDocument();
    expect(submissions).toEqual(['First passage.']);
    expect(invokeMock).not.toHaveBeenCalledWith('read_translation_clipboard');

    await translate('Second passage.', '第二段。');
    await fireEvent.keyDown(window, { key: 'n', metaKey: true });
    expect(await screen.findByRole('textbox', { name: '原文' })).toHaveValue('Second passage.');
    await fireEvent.click(screen.getByRole('button', { name: '新翻译' }));
    expect(submissions).toEqual(['First passage.', 'Second passage.']);
    expect(invokeMock.mock.calls.filter(([command]) => command === 'start_new_translation')).toHaveLength(2);
    expect(invokeMock).not.toHaveBeenCalledWith('cancel_translate', expect.anything());
  });

  it('marks the UI ready only after every listener is registered', async () => {
    // Reporting readiness while listeners were still attaching let the backend emit a trigger into
    // a window with no listener yet, which left that request's reservation pending forever.
    // Held in an object so the closure assignment is not narrowed away by control-flow analysis.
    const gate: { release: null | (() => void) } = { release: null };

    listenMock.mockImplementation((event: string, handler: (payload: unknown) => void) => {
      const registration = new Promise<void>((resolve) => {
        if (event === 'daemon-error') {
          // Hold the final registration open so ordering can be observed.
          gate.release = () => {
            registered.push({ event, handler });
            resolve();
          };
          return;
        }
        registered.push({ event, handler });
        resolve();
      });
      return registration.then(() => () => {});
    });

    render(TranslationWindowView);
    await screen.findByTestId('popup-status-bar');

    await vi.waitFor(() => {
      expect(gate.release).not.toBeNull();
    });

    // The last listener is still pending, so readiness must not have been reported.
    expect(invokeMock).not.toHaveBeenCalledWith('mark_ui_ready');

    gate.release?.();

    await vi.waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready');
    });
  });

  it.each([
    ['早安', 'Good morning', 'English', '英语', 'en'],
    ['Good morning', '早安', 'Chinese', '中文', 'zh'],
    ['Bonjour', '你好', 'Chinese', '中文', 'zh'],
  ])('shows the resolved target for %s without changing the preferred target', async (text, result, target, label, tag) => {
    activeConfig = { ...activeConfig, recipe: { ...defaultRecipe(), second: 'English' } };
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    await fireEvent.input(screen.getByRole('textbox'), { target: { value: text } });
    await fireEvent.click(screen.getByTestId('translate-submit'));
    const requests = () => invokeMock.mock.calls.filter(([command]) => command === 'translate_text');
    await vi.waitFor(() => expect(requests()).toHaveLength(1));
    const request = requests()[0][1];
    expect(request).toMatchObject({ text, sourceLang: 'auto', targetLang: 'Chinese' });
    const request_id = request.requestId;
    emit('translation-chunk', { request_id, content: ' ', target_lang: target });
    emit('translation-chunk', { request_id, content: result });
    await tick();
    expect(screen.getByTestId('translation-output')).toHaveAttribute('lang', tag);
    emit('translation-done', { request_id });
    await fireEvent.click(await screen.findByRole('button', { name: '翻译详情' }));
    expect(screen.getByTestId('popup-context-details')).toHaveTextContent(`自动检测 → ${label}`);
    expect(screen.getByTestId('translation-output')).toHaveTextContent(result);
    expect(screen.getByTestId('translation-output')).toHaveAttribute('lang', tag);
    expect(screen.getByLabelText('目标语言')).toHaveValue('Chinese');
    expect(screen.queryByRole('region', { name: '上次译文' })).toBeNull();
  });

  it('keeps the resolved target with the displayed result across profile changes, errors and cancellation', async () => {
    activeConfig = { ...activeConfig, recipe: { ...defaultRecipe(), second: 'English' } };
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    const requests = () => invokeMock.mock.calls.filter(([command]) => command === 'translate_text');
    triggerClipboardTranslation('早安', 1);
    await vi.waitFor(() => expect(requests()).toHaveLength(1));
    const first = requests()[0][1].requestId;
    emit('translation-chunk', { request_id: first, content: 'Good morning', target_lang: 'English' });
    emit('translation-usage', { request_id: first, usage: { prompt_tokens: 5, completion_tokens: 2, total_tokens: 7 } });
    emit('translation-done', { request_id: first });
    await tick();

    activeConfig = { ...activeConfig, active_profile_id: 'work', model: 'new-model', target_lang: 'Japanese' };
    emit('config-updated', activeConfig);
    await tick();
    expect(requests()).toHaveLength(1);
    expect(screen.getByLabelText('目标语言')).toHaveValue('Japanese');
    await fireEvent.click(screen.getByTestId('details-toggle-button'));
    expect(screen.getByTestId('popup-context-details')).toHaveTextContent('自动检测 → 英语');
    expect(screen.getByTestId('popup-context-details')).toHaveTextContent('deepseek-chat');

    await fireEvent.input(screen.getByRole('textbox'), { target: { value: 'Hello' } });
    for (const action of ['error', 'cancel']) {
      await fireEvent.click(screen.getByTestId('translate-submit'));
      const count = action === 'error' ? 2 : 3;
      await vi.waitFor(() => expect(requests()).toHaveLength(count));
      const request_id = requests()[count - 1][1].requestId;
      expect(screen.getByTestId('previous-translation-output')).toHaveAttribute('lang', 'en');
      emit('translation-chunk', { request_id, content: 'こんにちは', target_lang: 'Japanese' });
      await tick();
      expect(screen.getByTestId('translation-output')).toHaveAttribute('lang', 'ja');
      if (action === 'error') {
        emit('translation-error', { request_id, message: 'interrupted' });
        await tick();
      } else {
        await fireEvent.click(screen.getByRole('button', { name: '取消翻译' }));
      }
      emit('translation-chunk', { request_id, content: 'late', target_lang: 'French' });
      await tick();
      expect(screen.getByText('Good morning')).toHaveAttribute('lang', 'en');
      await fireEvent.click(screen.getByTestId('details-toggle-button'));
      expect(screen.getByTestId('popup-context-details')).toHaveTextContent('自动检测 → 英语');
      expect(screen.getByTestId('popup-context-details')).toHaveTextContent('deepseek-chat');
      expect(screen.getByTestId('popup-context-details')).toHaveTextContent('7 token');
    }
  });

  it('changes profile without sending text until explicit submission', async () => {
    render(TranslationWindowView);
    await screen.findByTestId('popup-status-bar');
    await vi.waitFor(() => {
      expect(registered.some((entry) => entry.event === 'trigger-translate')).toBe(true);
    });

    triggerClipboardTranslation('Hello world', 1);
    await vi.waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith(
        'translate_text',
        expect.objectContaining({ text: 'Hello world', model: 'deepseek-chat' }),
      );
    });

    const first = invokeMock.mock.calls.find(([command]) => command === 'translate_text')![1];
    emit('translation-chunk', { request_id: first.requestId, content: '你好' });
    emit('translation-done', { request_id: first.requestId });
    await tick();
    await fireEvent.change(screen.getByTestId('quick-profile-select'), {
      target: { value: 'work' },
    });

    await vi.waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('activate_translation_profile', {
        profileId: 'work',
      });
      expect(screen.getByLabelText('目标语言')).toHaveValue('English');
    });
    expect(invokeMock.mock.calls.filter(([command]) => command === 'translate_text')).toHaveLength(1);
    await fireEvent.click(screen.getByRole('button', { name: '翻译' }));
    await vi.waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith(
        'translate_text',
        expect.objectContaining({
          text: 'Hello world',
          model: 'deepseek-reasoner',
          targetLang: 'English',
          profileId: 'work',
        }),
      );
    });

    expect(invokeMock.mock.calls.filter(([command]) => command === 'translate_text')).toHaveLength(2);
  });

  it('keeps the completed translation and shows one sanitized history write warning', async () => {
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    triggerClipboardTranslation('Synthetic input', 5);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('translate_text', expect.anything()));
    const request_id = invokeMock.mock.calls.find(([name]) => name === 'translate_text')![1].requestId;
    emit('translation-chunk', { request_id, content: '可以复制的译文' });
    emit('translation-done', { request_id });
    emit('daemon-error', { code: 'history-write-failed', request_id, message: 'private-path/private-request', recoverable: true });
    await tick();
    expect(screen.getByTestId('translation-output')).toHaveTextContent('可以复制的译文');
    expect(screen.getAllByRole('alert')).toHaveLength(1);
    expect(screen.getByRole('alert')).toHaveTextContent('本次历史未保存');
    expect(screen.getByRole('alert')).not.toHaveTextContent('private');
    await fireEvent.click(screen.getByRole('button', { name: /关闭通知/ }));
    emit('translation-history-changed');
    await tick();
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('never labels a later saved translation with an earlier history warning', async () => {
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    const finish = async (dispatchId: number, output: string) => {
      triggerClipboardTranslation('Example ' + dispatchId, dispatchId);
      const calls = () => invokeMock.mock.calls.filter(([name]) => name === 'translate_text');
      await vi.waitFor(() => expect(calls()).toHaveLength(dispatchId));
      const request_id = calls()[dispatchId - 1][1].requestId;
      emit('translation-chunk', { request_id, content: output });
      emit('translation-done', { request_id });
      await tick();
      return request_id;
    };
    const first = await finish(1, '未保存的结果');
    const failure = { code: 'history-write-failed', request_id: first, recoverable: true };
    emit('daemon-error', failure);
    expect(await screen.findByRole('alert')).toHaveTextContent('本次历史未保存');
    await finish(2, '已保存的结果');
    emit('translation-history-changed');
    await tick();
    expect(screen.getByTestId('translation-output')).toHaveTextContent('已保存的结果');
    expect(screen.queryByRole('alert')).toBeNull();
    emit('daemon-error', failure);
    await tick();
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('confirms a copy only after the clipboard command succeeds', async () => {
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    triggerClipboardTranslation('Hello world', 1);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('translate_text', expect.anything()));
    const request = invokeMock.mock.calls.find(([command]) => command === 'translate_text')?.[1];
    emit('translation-chunk', { request_id: request.requestId, content: '你好，世界' });
    emit('translation-done', { request_id: request.requestId });

    const button = await screen.findByTestId('copy-translation');
    const originalInvoke = invokeMock.getMockImplementation();
    let finishCopy!: () => void;
    const pendingCopy = new Promise<void>((resolve) => { finishCopy = resolve; });
    invokeMock.mockImplementation((command: string, ...args: unknown[]) =>
      command === 'copy_result_to_clipboard' ? pendingCopy : originalInvoke?.(command, ...args),
    );
    await fireEvent.click(button);
    expect(invokeMock).toHaveBeenCalledWith('copy_result_to_clipboard', { text: '你好，世界' });
    expect(button).not.toHaveTextContent('已复制');
    finishCopy();
    await vi.waitFor(() => expect(button).toHaveTextContent('已复制'));
  });

  it.each(['switch', 'cancel', 'unchanged'])('honors the confirmed current history destination during draft replacement (%s)', async (action) => {
    const approved = {
      active_profile_id: 'local-b', provider: 'compatible' as const,
      api_base_url: 'http://127.0.0.1:1234/v1', model: 'local-b',
    };
    activeConfig = { ...activeConfig, ...approved };
    const fallback = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation((command: string) =>
      command === 'release_request_reservation' ? Promise.resolve() : fallback(command));
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    const editor = screen.getByRole('textbox', { name: '原文' });
    await fireEvent.input(editor, { target: { value: 'Keep this draft' } });
    const confirm = vi.spyOn(window, 'confirm').mockImplementation(() => {
      if (action === 'switch') activeConfig = {
        ...activeConfig, active_profile_id: 'c', api_base_url: 'https://c.invalid', model: 'other',
      };
      return action !== 'cancel';
    });
    emit('trigger-translate', { text: 'Replay A', dispatch_id: 77, approved_current: approved });
    expect(confirm).toHaveBeenCalledOnce();
    confirm.mockRestore();
    await tick();
    await tick();
    const requests = invokeMock.mock.calls.filter(([name]) => name === 'translate_text');
    if (action === 'unchanged') {
      expect(requests).toHaveLength(1);
      expect(requests[0][1]).toMatchObject({ profileId: 'local-b', apiBaseUrl: approved.api_base_url, dispatchId: 77 });
    } else {
      expect(requests).toHaveLength(0);
      expect(invokeMock).toHaveBeenCalledWith('release_request_reservation', { dispatchId: 77 });
      if (action === 'cancel') expect(editor).toHaveValue('Keep this draft');
    }
  });

  it.each(['changed', 'read failed', 'changed during read'])(
    'does not turn a blocked replay into an ordinary retry to an unapproved service (%s)', async (reason) => {
      const approved = {
        active_profile_id: 'b', provider: 'compatible' as const,
        api_base_url: 'http://127.0.0.1:1234/v1', model: 'fixture-b',
      };
      activeConfig = { ...activeConfig, ...approved };
      render(TranslationWindowView);
      await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
      const editor = screen.getByRole('textbox', { name: '原文' });
      await fireEvent.input(editor, { target: { value: 'Existing draft' } });
      const original = activeConfig;
      const confirm = vi.spyOn(window, 'confirm').mockImplementation(() => {
        activeConfig = { ...original, active_profile_id: 'c', api_base_url: 'https://c.invalid' };
        return true;
      });
      const fallback = invokeMock.getMockImplementation()!;
      let read = false;
      invokeMock.mockImplementation((command: string) => {
        if (command === 'release_request_reservation') return Promise.resolve();
        if (command === 'get_config' && !read) {
          read = true;
          if (reason === 'read failed') return Promise.reject(new Error('offline'));
          if (reason === 'changed during read') {
            emit('config-updated', activeConfig);
            return Promise.resolve(original);
          }
        }
        return fallback(command);
      });
      emit('trigger-translate', { text: 'History A', dispatch_id: 82, approved_current: approved });
      confirm.mockRestore();
      await vi.waitFor(() => expect(invokeMock.mock.calls.some(([name]) =>
        name === 'release_request_reservation' || name === 'translate_text')).toBe(true));
      await tick();
      const retry = screen.queryByRole('button', { name: '重试' });
      if (retry) await fireEvent.click(retry);
      await tick();
      expect(invokeMock.mock.calls.filter(([name]) => name === 'translate_text')).toEqual([]);
      expect(invokeMock).toHaveBeenCalledWith('release_request_reservation', { dispatchId: 82 });
      expect(screen.getByRole('alert')).toHaveTextContent('重新确认');
      expect(retry).toBeNull();
      expect(editor).toHaveValue('Existing draft');
    },
  );

  it('keeps the original stdio launch binding when retrying a rejected history dispatch', async () => {
    const binding = 'v1:8a0a687c77ad721602b14546f579f088a932823126124a54553bd507be117bf7';
    const original = {
      ...activeConfig, active_profile_id: 'script', provider: 'mcp', api_base_url: 'stdio:node',
      model: 'translate', recipe: { args: ['a.js', '--private=synthetic'], env_name: 'FIXTURE_CREDENTIAL' },
    };
    const fallback = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation((command: string) => {
      if (command === 'release_request_reservation') return Promise.resolve();
      if (command === 'translate_text') return Promise.reject('本次翻译已被取消或替换。');
      return fallback(command);
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    emit('trigger-translate', {
      text: 'History A', dispatch_id: 95, original_config: original,
      approved_current: replayDestination(activeConfig),
    });
    const retry = await screen.findByRole('button', { name: '重试' });
    emit('config-updated', { ...original, recipe: { ...original.recipe, args: ['b.js'] } });
    await fireEvent.click(retry);
    const calls = () => invokeMock.mock.calls.filter(([name]) => name === 'translate_text');
    await vi.waitFor(() => expect(calls()).toHaveLength(2));
    expect(calls()[0][1].dispatchId).toBe(95);
    expect(calls()[1][1].dispatchId).toBeUndefined();
    expect(calls()[1][1].historyStdioBinding).toBe(binding);
    expect(JSON.stringify(calls()[1][1])).not.toContain('a.js');
    await fireEvent.click(screen.getByTestId('translate-submit'));
    await vi.waitFor(() => expect(calls()).toHaveLength(3));
    expect(calls()[2][1].historyStdioBinding).toBe(binding);
  });

  it('leaves Escape to the native replay dialog without closing the recent list or editor', async () => {
    Object.assign(HTMLDialogElement.prototype, {
      showModal(this: HTMLDialogElement) { this.setAttribute('open', ''); },
      close(this: HTMLDialogElement) { this.removeAttribute('open'); },
    });
    activeConfig = { ...activeConfig, api_base_url: 'https://b.invalid' };
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    const editor = screen.getByRole('textbox', { name: '原文' });
    await fireEvent.input(editor, { target: { value: 'My draft' } });
    await fireEvent.click(screen.getByTestId('recent-toggle-button'));
    await fireEvent.click(await screen.findByTestId('recent-retry-recent-1'));
    const dialog = screen.getByRole('dialog');
    const escape = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
    screen.getByText('确认发送到原方案').dispatchEvent(escape);
    await tick();
    expect(escape.defaultPrevented).toBe(false);
    const cancel = new Event('cancel', { cancelable: true });
    expect(dialog.dispatchEvent(cancel)).toBe(true);
    dialog.removeAttribute('open');
    await tick();
    expect(screen.queryByText('确认发送到原方案')).toBeNull();
    expect(screen.getByTestId('recent-translation-list')).toBeInTheDocument();
    expect(editor).toHaveValue('My draft');
    expect(invokeMock).not.toHaveBeenCalledWith('dismiss_translation_window');
    expect(invokeMock).not.toHaveBeenCalledWith('replay_translation_history_entry', expect.anything());
    expect(invokeMock).not.toHaveBeenCalledWith('translate_text', expect.anything());
  });

  it.each(['cancel', 'switch', 'local only', 'approve'])('checks recent replay before sending to a different service (%s)', async (action) => {
    Object.assign(HTMLDialogElement.prototype, {
      showModal(this: HTMLDialogElement) { this.setAttribute('open', ''); },
      close(this: HTMLDialogElement) { this.removeAttribute('open'); },
    });
    const local = {
      active_profile_id: 'local', provider: 'compatible' as const,
      api_base_url: 'http://127.0.0.1:1234/v1', model: 'local',
    };
    activeConfig = { ...activeConfig, ...local };
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    await fireEvent.click(screen.getByTestId('recent-toggle-button'));
    await fireEvent.click(await screen.findByTestId('recent-retry-recent-1'));
    const replays = () => invokeMock.mock.calls.filter(([name]) => name === 'replay_translation_history_entry');
    expect(replays()).toHaveLength(0);
    const dialog = screen.getByRole('dialog');
    expect(dialog).toHaveTextContent('api.deepseek.com');
    expect(dialog).toHaveTextContent('127.0.0.1:1234');
    if (action === 'switch') emit('config-updated', baseConfig);
    if (action === 'local only') emit('config-updated', {
      ...activeConfig, desktop: { ...defaultDesktop(), local_only: true },
    });
    await tick();
    if (action === 'cancel') await fireEvent.click(screen.getByText('取消'));
    else await fireEvent.click(screen.getByText('确认发送到原方案'));
    if (action === 'approve') {
      expect(replays()).toEqual([['replay_translation_history_entry', {
        entryId: recentEntry.id, retryWithOriginal: true, approvedCurrent: local,
      }]]);
    } else expect(replays()).toHaveLength(0);
  });

  it('invalidates open recent history on removal and ignores out-of-order refreshes', async () => {
    const other = { ...recentEntry, id: 'recent-2', source_text: 'Other', translated_text: '其他' };
    let saved = [recentEntry, other];
    let delay = false;
    let deliver!: () => void;
    const fallback = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation((command: string) => {
      if (command !== 'get_translation_history') return fallback(command);
      const snapshot = saved;
      if (delay) return new Promise((resolve) => { deliver = () => resolve(snapshot); });
      return Promise.resolve(snapshot);
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    emit('translation-history-changed');
    expect(invokeMock).not.toHaveBeenCalledWith('get_translation_history');
    const editor = screen.getByRole('textbox', { name: '原文' });
    await fireEvent.input(editor, { target: { value: 'My draft' } });
    await fireEvent.click(screen.getByTestId('recent-toggle-button'));
    expect(await screen.findByTestId('recent-copy-recent-1')).toBeInTheDocument();
    saved = [other];
    emit('translation-history-changed');
    await tick();
    await tick();
    expect(screen.queryByTestId('recent-copy-recent-1')).toBeNull();
    expect(screen.getByTestId('recent-translation-list')).toHaveTextContent('Other');
    delay = true;
    emit('translation-history-changed');
    delay = false;
    saved = [];
    emit('translation-history-changed');
    expect(await screen.findByText('暂无记录')).toBeInTheDocument();
    deliver();
    await tick();
    expect(screen.queryByTestId('recent-copy-recent-2')).toBeNull();
    expect(editor).toHaveValue('My draft');
    expect(invokeMock).not.toHaveBeenCalledWith('copy_result_to_clipboard', expect.anything());
  });

  it('copies a recent item by ID so deletion can invalidate an old list action', async () => {
    render(TranslationWindowView);
    await fireEvent.click(await screen.findByTestId('recent-toggle-button'));
    await fireEvent.click(await screen.findByTestId('recent-copy-recent-1'));
    expect(invokeMock).not.toHaveBeenCalledWith('copy_result_to_clipboard', expect.anything());
    expect(invokeMock).toHaveBeenCalledWith('copy_translation_history_entry', { entryId: recentEntry.id });
  });

  it('loads recent history on demand and routes copy and original-config retry actions', async () => {
    render(TranslationWindowView);
    await screen.findByTestId('popup-status-bar');

    await fireEvent.click(screen.getByTestId('recent-toggle-button'));
    expect(await screen.findByTestId('recent-translation-list')).toHaveTextContent('Hello world');
    expect(invokeMock).toHaveBeenCalledWith('get_translation_history');

    await fireEvent.click(screen.getByTestId('recent-copy-recent-1'));
    expect(invokeMock).toHaveBeenCalledWith('copy_translation_history_entry', {
      entryId: 'recent-1',
    });

    await fireEvent.click(screen.getByTestId('recent-retry-recent-1'));
    expect(invokeMock).toHaveBeenCalledWith('replay_translation_history_entry', {
      entryId: 'recent-1',
      retryWithOriginal: true,
      approvedCurrent: {
        active_profile_id: baseConfig.active_profile_id, provider: baseConfig.provider,
        api_base_url: baseConfig.api_base_url, model: baseConfig.model,
      },
    });
  });

  it('keeps a provider request active after twenty seconds and displays its eventual result', async () => {
    invokeMock.mockImplementation(async (command: string) => {
      if (command === 'get_config') return baseConfig;
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    emit('show-empty-translation');
    const editor = await screen.findByRole('textbox', { name: '原文' });
    await fireEvent.input(editor, { target: { value: 'Wait for the response.' } });

    vi.useFakeTimers();
    try {
      await fireEvent.keyDown(editor, { key: 'Enter', ctrlKey: true });
      const request = invokeMock.mock.calls.find(([command]) => command === 'translate_text')?.[1];
      expect(request?.text).toBe('Wait for the response.');
      await vi.advanceTimersByTimeAsync(21_000);
      expect(screen.getByTestId('popup-loading-state')).toBeInTheDocument();
      expect(screen.queryByRole('alert')).not.toBeInTheDocument();

      emit('translation-chunk', { request_id: request.requestId, content: '请等待回复。' });
      emit('translation-done', { request_id: request.requestId });
      await tick();
      expect(screen.getByTestId('translation-output')).toHaveTextContent('请等待回复。');
    } finally {
      vi.useRealTimers();
    }
  });

  it('keeps the independent editor and output scroll positions during streaming', async () => {
    let requestId = 0;
    invokeMock.mockImplementation(async (command: string, request?: { requestId: number }) => {
      if (command === 'get_config') return { ...baseConfig, window_pinned: true };
      if (command === 'translate_text' && request) requestId = request.requestId;
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    emit('show-empty-translation');
    const editor = await screen.findByRole('textbox', { name: '原文' });
    await fireEvent.input(editor, { target: { value: 'The documents are on my desk.' } });
    await fireEvent.keyDown(editor, { key: 'Enter', ctrlKey: true });
    await vi.waitFor(() => expect(requestId).toBeGreaterThan(0));

    const viewport = screen.getByRole('region', { name: '译文' }).querySelector('.output')!;
    editor.scrollTop = 42;
    const cancel = screen.getByRole('button', { name: '取消翻译' });
    emit('translation-chunk', { request_id: requestId, content: '\n  ' });
    await tick();
    expect(screen.getByTestId('popup-loading-state')).toBeInTheDocument();
    expect(screen.queryByTestId('translation-output')).not.toBeInTheDocument();
    expect(viewport.scrollTop).toBe(0);

    emit('translation-chunk', { request_id: requestId, content: '文件' });
    await vi.waitFor(() => expect(viewport.scrollTop).toBe(0));
    expect(screen.getByTestId('translation-output').textContent).toBe('\n  文件');
    expect(editor).toHaveFocus();
    expect(screen.getByRole('button', { name: '取消翻译' })).toBe(cancel);

    viewport.scrollTop = 14;
    emit('translation-chunk', { request_id: requestId, content: '在我的桌上。' });
    await vi.waitFor(() => expect(screen.getByTestId('translation-output').textContent).toBe('\n  文件在我的桌上。'));
    expect(viewport.scrollTop).toBe(14);
    expect(editor.scrollTop).toBe(42);
  });

  it('shows the first text immediately, batches later chunks, and flushes the final text before completion', async () => {
    let requestId = 0;
    invokeMock.mockImplementation(async (command: string, request?: { requestId: number }) => {
      if (command === 'get_config') return baseConfig;
      if (command === 'translate_text' && request) requestId = request.requestId;
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    triggerClipboardTranslation('Translate this complete sentence.', 1);
    await vi.waitFor(() => expect(requestId).toBeGreaterThan(0));

    vi.useFakeTimers({ toFake: ['requestAnimationFrame', 'cancelAnimationFrame'] });
    try {
      emit('translation-chunk', { request_id: requestId, content: '请' });
      await tick();
      expect(screen.getByTestId('translation-output')).toHaveTextContent('请');

      emit('translation-chunk', { request_id: requestId, content: '将' });
      emit('translation-chunk', { request_id: requestId, content: '文件' });
      await tick();
      expect(screen.getByTestId('translation-output').textContent).toBe('请');

      vi.advanceTimersToNextFrame();
      await tick();
      expect(screen.getByTestId('translation-output')).toHaveTextContent('请将文件');

      emit('translation-chunk', { request_id: requestId, content: '放到桌上。' });
      emit('translation-done', { request_id: requestId });
      await tick();
      expect(screen.getByTestId('translation-output')).toHaveTextContent('请将文件放到桌上。');
      expect(screen.getByRole('button', { name: '复制译文' })).toBeEnabled();

      vi.advanceTimersToNextFrame();
      await tick();
      expect(screen.getByTestId('translation-output').textContent).toBe('请将文件放到桌上。');
    } finally {
      vi.useRealTimers();
    }
  });

  it.each(['waiting', 'streaming'])('returns to the original source when cancelling a %s clipboard request', async (phase) => {
    const requests: Array<{ text: string; requestId: number }> = [];
    const cancelledStart: { reject?: (error: string) => void } = {};
    invokeMock.mockImplementation(async (command: string, request?: (typeof requests)[number]) => {
      if (command === 'get_config') return baseConfig;
      if (command === 'translate_text' && request) {
        requests.push(request);
        if (phase === 'waiting' && requests.length === 1) {
          await new Promise<void>((_, reject) => { cancelledStart.reject = reject; });
        }
      }
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    const source = 'Keep this whole sentence.';
    triggerClipboardTranslation(source, 1);
    await vi.waitFor(() => expect(requests).toHaveLength(1));
    const cancelledId = requests[0].requestId;
    const cancel = screen.getByRole('button', { name: '取消翻译' });

    if (phase === 'streaming') {
      emit('translation-chunk', { request_id: cancelledId, content: '未完成的' });
      expect(await screen.findByTestId('translation-output')).toHaveTextContent('未完成的');
      expect(screen.getByRole('button', { name: '取消翻译' })).toBe(cancel);
      emit('translation-chunk', { request_id: cancelledId, content: '即将显示的旧片段' });
    }
    await fireEvent.click(cancel);
    expect(invokeMock).toHaveBeenCalledWith('cancel_translate', { requestId: cancelledId });
    const editor = await screen.findByRole('textbox', { name: '原文' });
    expect(editor).toHaveFocus();
    expect(editor).toHaveValue(source);
    expect(editor).not.toHaveAttribute('readonly');
    triggerAutomaticTranslation('Do not overwrite the recovered editor.', 80);
    expect(invokeMock).toHaveBeenCalledWith('release_request_reservation', { dispatchId: 80 });
    expect(editor).toHaveValue(source);
    emit('translation-chunk', { request_id: cancelledId, content: '迟到的片段' });
    emit('translation-done', { request_id: cancelledId });
    await tick();
    expect(screen.queryByTestId('translation-output')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '复制译文' })).not.toBeInTheDocument();
    expect(requests).toHaveLength(1);

    await fireEvent.keyDown(editor, { key: 'Enter', ctrlKey: true });
    expect(requests.map((request) => request.text)).toEqual([source, source]);
    cancelledStart.reject?.('本次翻译已被取消或替换。');
    await tick();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    emit('translation-chunk', { request_id: requests[1].requestId, content: '保留整句话。' });
    emit('translation-done', { request_id: requests[1].requestId });
    await fireEvent.click(await screen.findByRole('button', { name: '复制译文' }));
    expect(invokeMock).toHaveBeenCalledWith('copy_result_to_clipboard', { text: '保留整句话。' });
  });

  it.each(['window button', 'system close'])('recalls the editable source after the %s stops a request', async (closeMethod) => {
    let requestId = 0;
    invokeMock.mockImplementation(async (command: string, request?: { requestId: number }) => {
      if (command === 'get_config') return baseConfig;
      if (command === 'translate_text' && request) requestId = request.requestId;
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    emit('show-empty-translation');
    const editor = await screen.findByRole('textbox', { name: '原文' });
    await fireEvent.input(editor, { target: { value: 'A paragraph worth keeping.' } });
    await fireEvent.keyDown(editor, { key: 'Enter', ctrlKey: true });
    emit('translation-chunk', { request_id: requestId, content: '被中断' });
    expect(await screen.findByTestId('translation-output')).toBeInTheDocument();

    if (closeMethod === 'system close') {
      const preventDefault = vi.fn();
      await closeRequestedMock.mock.calls[0][0]({ preventDefault });
      expect(preventDefault).toHaveBeenCalledOnce();
    } else {
      await fireEvent.click(screen.getByRole('button', { name: '关闭翻译窗' }));
    }
    expect(invokeMock).toHaveBeenCalledWith('cancel_translate', { requestId });
    expect(invokeMock).toHaveBeenCalledWith('dismiss_translation_window');
    emit('show-existing-translation');
    const recalledEditor = await screen.findByRole('textbox', { name: '原文' });
    expect(recalledEditor).toHaveValue('A paragraph worth keeping.');
    expect(recalledEditor).toHaveFocus();
    expect(screen.queryByTestId('translation-output')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '复制译文' })).not.toBeInTheDocument();
  });

  it('offers a retry when the provider completes without any readable text', async () => {
    let requestId = 0;
    invokeMock.mockImplementation(async (command: string, request?: { requestId: number }) => {
      if (command === 'get_config') return baseConfig;
      if (command === 'translate_text' && request) requestId = request.requestId;
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    triggerClipboardTranslation('Empty stream response.', 1);
    await vi.waitFor(() => expect(requestId).toBeGreaterThan(0));
    emit('translation-done', { request_id: requestId });

    expect(await screen.findByRole('button', { name: '重试' })).toBeEnabled();
    expect(screen.getByRole('alert')).toHaveTextContent('翻译服务未返回译文。请重试。');
    expect(screen.queryByRole('button', { name: '复制译文' })).not.toBeInTheDocument();
  });

  it('uses the live profile to submit from the editor even if its config event has not arrived', async () => {
    type Request = { text: string; profileId: string; targetLang: string; requestId: number };
    const requests: Request[] = [];
    let activeConfig = baseConfig;
    invokeMock.mockImplementation(async (command: string, request?: Request) => {
      if (command === 'get_config') return activeConfig;
      if (command === 'translate_text' && request) requests.push(request);
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    triggerClipboardTranslation('First text.', 1);
    await vi.waitFor(() => expect(requests).toHaveLength(1));
    emit('translation-chunk', { request_id: requests[0].requestId, content: '第一段译文。' });
    emit('translation-done', { request_id: requests[0].requestId });
    expect(await screen.findByText('第一段译文。')).toHaveAttribute('lang', 'zh');

    activeConfig = { ...baseConfig, active_profile_id: 'japanese', model: 'new-model', source_lang: 'French', target_lang: 'Japanese' };
    const editor = screen.getByRole('textbox', { name: '原文' });
    expect(editor).toHaveAttribute('lang', '');
    await fireEvent.input(editor, { target: { value: 'Texte modifié.' } });
    await fireEvent.keyDown(editor, { key: 'Enter', ctrlKey: true });

    await vi.waitFor(() => expect(requests[1]).toMatchObject({
      text: 'Texte modifié.', profileId: 'japanese', targetLang: 'Japanese', model: 'new-model',
    }));
    expect(screen.getByLabelText('目标语言')).toHaveValue('Japanese');
    expect(screen.getByTestId('previous-translation-output')).toHaveTextContent('第一段译文。');
    expect(screen.getByTestId('previous-translation-output')).toHaveAttribute('lang', 'zh');
    expect(editor).toHaveAttribute('lang', 'fr');

    await fireEvent.click(screen.getByRole('button', { name: '取消翻译' }));
    expect(screen.getByRole('textbox', { name: '原文' })).toHaveValue('Texte modifié.');
    await fireEvent.click(screen.getByTestId('details-toggle-button'));
    expect(screen.getByTestId('popup-context-details')).toHaveTextContent('deepseek-chat');
    expect(screen.getByTestId('popup-context-details')).not.toHaveTextContent('日语');
  });

  it('keeps the replay languages on a result when an unchanged source opens in another language pair', async () => {
    let requestId = 0;
    invokeMock.mockImplementation(async (command: string, request?: { requestId: number }) => {
      if (command === 'get_config') return { ...baseConfig, target_lang: 'Japanese' };
      if (command === 'translate_text' && request) requestId = request.requestId;
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    const source = 'يرجى مراجعة التقرير.';
    emit('trigger-translate', {
      text: source, dispatch_id: 1, approved_current: replayDestination(activeConfig),
      original_config: { ...baseConfig, source_lang: 'Arabic', target_lang: 'English' },
    });
    await vi.waitFor(() => expect(requestId).toBeGreaterThan(0));
    emit('translation-chunk', { request_id: requestId, content: 'Please review the report.' });
    emit('translation-done', { request_id: requestId });

    const result = await screen.findByTestId('translation-output');
    expect(result).toHaveAttribute('lang', 'en');
    const editor = screen.getByRole('textbox', { name: '原文' });
    expect(editor).toHaveValue(source);
    expect(editor).toHaveAttribute('lang', 'ar');
    expect(screen.getByLabelText('目标语言')).toHaveValue('English');
  });

  it.each([false, true])('retries at the selected local endpoint (pending profile update: %s)', async (pendingUpdate) => {
    const original = activeConfig;
    const fallback = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation(async (command: string) => {
      const result = await fallback(command);
      if (command === 'activate_translation_profile') {
        activeConfig = {
          ...activeConfig, provider: 'compatible', api_base_url: 'http://127.0.0.1:8787/v1',
          api_key: '', model: 'local', desktop: { ...defaultDesktop(), local_only: true },
        };
      }
      return result;
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    const requests = () => invokeMock.mock.calls.filter(([cmd]) => cmd === 'translate_text').map(([, args]) => args);
    triggerClipboardTranslation('Retry locally.', 1);
    await vi.waitFor(() => expect(requests()).toHaveLength(1));
    expect(requests()[0]).toMatchObject({ profileId: 'default', apiBaseUrl: baseConfig.api_base_url });
    emit('translation-error', { request_id: requests()[0].requestId, message: 'Timeout' });
    const retry = await screen.findByRole('button', { name: '重试' });
    const selector = screen.getByLabelText('翻译方案');
    await fireEvent.change(selector, { target: { value: 'work' } });
    await vi.waitFor(() => expect(screen.getByText('工作 · local')).toBeInTheDocument());
    expect(selector).toHaveValue('work');
    expect(requests()).toHaveLength(1);
    if (pendingUpdate) activeConfig = original;
    await fireEvent.click(retry);
    await vi.waitFor(() => expect(requests()).toHaveLength(2));
    expect(requests()[1]).toMatchObject({
      text: 'Retry locally.', profileId: 'work', apiBaseUrl: 'http://127.0.0.1:8787/v1',
      provider: 'compatible', model: 'local', credentialRef: '', targetLang: 'English',
    });
  });

  it('keeps an explicit retry selection visible if the next attempt also fails', async () => {
    const local = {
      ...activeConfig, provider: 'compatible' as const, api_base_url: 'http://localhost:8787/v1', api_key: '',
    };
    activeConfig = local;
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    const requests = () => invokeMock.mock.calls.filter(([cmd]) => cmd === 'translate_text').map(([, args]) => args);
    triggerClipboardTranslation('Keep the chosen profile visible.', 1);
    await vi.waitFor(() => expect(requests()).toHaveLength(1));
    emit('translation-error', { request_id: requests()[0].requestId, message: 'Timeout' });
    const retry = await screen.findByRole('button', { name: '重试' });
    const selector = screen.getByLabelText('翻译方案');
    await fireEvent.change(selector, { target: { value: 'work' } });
    await vi.waitFor(() => expect(selector).toHaveValue('work'));
    activeConfig = local;
    emit('config-updated', activeConfig);
    await tick();
    expect(selector).toHaveValue('work');
    await fireEvent.click(retry);
    await vi.waitFor(() => expect(requests()).toHaveLength(2));
    expect(requests()[1]).toMatchObject({ profileId: 'work', apiBaseUrl: baseConfig.api_base_url });
    emit('translation-error', { request_id: requests()[1].requestId, message: 'Timeout' });
    const again = await screen.findByRole('button', { name: '重试' });
    expect(selector).toHaveValue('work');
    await fireEvent.click(again);
    expect(requests()).toHaveLength(3);
    expect(requests()[2]).toMatchObject({ profileId: 'work', apiBaseUrl: baseConfig.api_base_url });
  });

  it('identifies the original retry destination when a background change selects a different profile', async () => {
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    triggerClipboardTranslation('Retry this request.', 1);
    const requests = () => invokeMock.mock.calls.filter(([cmd]) => cmd === 'translate_text');
    await vi.waitFor(() => expect(requests()).toHaveLength(1));
    emit('translation-error', { request_id: requests()[0][1].requestId, message: 'Timeout' });
    await screen.findByRole('button', { name: '重试' });
    activeConfig = {
      ...activeConfig, active_profile_id: 'work', provider: 'compatible', api_key: '',
      api_base_url: 'http://localhost:8787/v1',
    };
    emit('config-updated', activeConfig);
    await tick();
    expect(screen.getByLabelText('翻译方案')).toHaveValue('work');
    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent('默认');
    expect(alert).toHaveTextContent('https://api.deepseek.com');
    expect(alert).not.toHaveTextContent(baseConfig.api_key);
    await fireEvent.input(screen.getByRole('textbox'), { target: { value: 'Edited draft.' } });
    expect(alert).not.toHaveTextContent('https://api.deepseek.com');
    await fireEvent.click(screen.getByRole('button', { name: '重试' }));
    await vi.waitFor(() => expect(requests()).toHaveLength(2));
    expect(requests()[1][1]).toMatchObject({ profileId: 'work', apiBaseUrl: activeConfig.api_base_url });
  });

  it.each([
    ['compatible', 'https://private-user:private-pass@remote.test:9443/private-path?key=private-query#private-fragment', 'https://remote.test:9443'],
    ['mcp', 'stdio:private-command --token private-argument', 'MCP 外部程序'],
  ] as const)('shows a safe %s destination for an unchanged retry', async (provider, address, label) => {
    activeConfig = { ...activeConfig, provider, api_base_url: address, api_key: 'private-credential' };
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    triggerClipboardTranslation('Retry this request.', 1);
    const requests = () => invokeMock.mock.calls.filter(([cmd]) => cmd === 'translate_text');
    await vi.waitFor(() => expect(requests()).toHaveLength(1));
    emit('translation-error', { request_id: requests()[0][1].requestId, message: 'Timeout' });
    const retry = await screen.findByRole('button', { name: '重试' });
    emit('config-updated', { ...baseConfig, active_profile_id: 'work' });
    await tick();
    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent(label);
    expect(alert).not.toHaveTextContent(/private-|key=|--token/);
    expect(requests()).toHaveLength(1);
    await fireEvent.click(retry);
    expect(requests()).toHaveLength(2);
    expect(requests()[1][1]).toMatchObject({ profileId: 'default', apiBaseUrl: address, provider });
  });

  it('does not retry the old destination if the newly activated profile cannot be read', async () => {
    const fallback = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation(async (command: string) => {
      if (command === 'get_config' && activeConfig.active_profile_id === 'work') throw new Error('offline');
      return fallback(command);
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    triggerClipboardTranslation('Confirm the destination.', 1);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('translate_text', expect.anything()));
    const first = invokeMock.mock.calls.find(([cmd]) => cmd === 'translate_text')![1];
    emit('translation-error', { request_id: first.requestId, message: 'Timeout' });
    await screen.findByRole('button', { name: '重试' });
    await fireEvent.change(screen.getByLabelText('翻译方案'), { target: { value: 'work' } });
    expect(await screen.findByRole('button', { name: '服务设置' })).toBeEnabled();
    expect(screen.queryByRole('button', { name: '重试' })).toBeNull();
    expect(screen.getByRole('button', { name: '翻译' })).toBeDisabled();
    emit('config-updated', activeConfig);
    const retry = await screen.findByRole('button', { name: '重试' });
    expect(invokeMock.mock.calls.filter(([cmd]) => cmd === 'translate_text')).toHaveLength(1);
    await fireEvent.click(retry);
    const requests = invokeMock.mock.calls.filter(([cmd]) => cmd === 'translate_text');
    expect(requests).toHaveLength(2);
    expect(requests[1][1]).toMatchObject({ profileId: 'work', model: 'deepseek-reasoner' });
  });

  it('keeps the selected profile usable when its save event arrives before a failed read', async () => {
    const fallback = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation(async (command: string) => {
      if (command === 'get_config' && activeConfig.active_profile_id === 'work') throw new Error('offline');
      const result = await fallback(command);
      if (command === 'activate_translation_profile') emit('config-updated', activeConfig);
      return result;
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    triggerClipboardTranslation('Use the confirmed profile.', 1);
    const requests = () => invokeMock.mock.calls.filter(([cmd]) => cmd === 'translate_text');
    await vi.waitFor(() => expect(requests()).toHaveLength(1));
    emit('translation-error', { request_id: requests()[0][1].requestId, message: 'Timeout' });
    await screen.findByRole('button', { name: '重试' });
    const selector = screen.getByLabelText('翻译方案');
    await fireEvent.change(selector, { target: { value: 'work' } });
    await vi.waitFor(() => expect(selector).toBeEnabled());
    expect(selector).toHaveValue('work');
    expect(requests()).toHaveLength(1);
    await fireEvent.click(screen.getByRole('button', { name: '重试' }));
    expect(requests()).toHaveLength(2);
    expect(requests()[1][1]).toMatchObject({ profileId: 'work', model: 'deepseek-reasoner' });
  });

  it('does not submit the old automatic task when the new profile cannot be confirmed', async () => {
    const fallback = invokeMock.getMockImplementation()!;
    let failRead = true;
    invokeMock.mockImplementation(async (command: string) => {
      if (command === 'get_config' && activeConfig.active_profile_id === 'work' && failRead) {
        failRead = false;
        throw new Error('offline');
      }
      const result = await fallback(command);
      if (command === 'activate_translation_profile') {
        activeConfig = { ...activeConfig, api_base_url: 'http://localhost:8787/v1', provider: 'compatible', api_key: '' };
      }
      return result;
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    const requests = () => invokeMock.mock.calls.filter(([cmd]) => cmd === 'translate_text');
    emit('automatic-translation', { text: 'Retain this text.', config: activeConfig, token: 5, icon: false, automatic: true });
    await vi.waitFor(() => expect(requests()).toHaveLength(1));
    emit('translation-error', { request_id: requests()[0][1].requestId, message: 'Timeout' });
    await screen.findByRole('button', { name: '重试' });
    const selector = screen.getByLabelText('翻译方案');
    await fireEvent.change(selector, { target: { value: 'work' } });
    await screen.findByRole('button', { name: '服务设置' });
    await fireEvent.click(screen.getByRole('button', { name: '翻译' }));
    await fireEvent.keyDown(screen.getByRole('textbox'), { key: 'Enter', ctrlKey: true });
    expect(requests().map(([, args]) => args.apiBaseUrl)).toEqual([baseConfig.api_base_url]);
    expect(selector).toBeEnabled();
    await fireEvent.change(selector, { target: { value: 'work' } });
    await vi.waitFor(() => expect(selector).toHaveValue('work'));
    await fireEvent.click(screen.getByRole('button', { name: '翻译' }));
    await vi.waitFor(() => expect(requests()).toHaveLength(2));
    expect(requests()[1][1]).toMatchObject({ profileId: 'work', apiBaseUrl: 'http://localhost:8787/v1' });
  });

  it('blocks retry until a pending profile switch has settled', async () => {
    let finish!: () => void;
    const activation = new Promise<void>(resolve => { finish = resolve; });
    const fallback = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation(async (command: string) => {
      if (command === 'activate_translation_profile') await activation;
      return fallback(command);
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    triggerClipboardTranslation('Wait for the new profile.', 1);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('translate_text', expect.anything()));
    const first = invokeMock.mock.calls.find(([command]) => command === 'translate_text')![1];
    emit('translation-error', { request_id: first.requestId, message: 'Timeout' });
    const retry = await screen.findByRole('button', { name: '重试' });
    await fireEvent.change(screen.getByLabelText('翻译方案'), { target: { value: 'work' } });
    expect(retry).toBeDisabled();
    finish();
    await vi.waitFor(() => expect(retry).toBeEnabled());
    expect(invokeMock.mock.calls.filter(([cmd]) => cmd === 'translate_text')).toHaveLength(1);
  });

  it('keeps the local profile selected when activation of a cloud profile is denied', async ({ onTestFinished }) => {
    activeConfig = {
      ...activeConfig, provider: 'compatible', api_base_url: 'http://localhost:8787/v1',
      api_key: '', desktop: { ...defaultDesktop(), local_only: true },
    };
    const fallback = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation(async (command: string) => {
      if (command === 'activate_translation_profile') throw new Error('local only');
      return fallback(command);
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    triggerClipboardTranslation('Stay local.', 1);
    const requests = () => invokeMock.mock.calls.filter(([cmd]) => cmd === 'translate_text');
    await vi.waitFor(() => expect(requests()).toHaveLength(1));
    emit('translation-error', { request_id: requests()[0][1].requestId, message: 'Timeout' });
    const retry = await screen.findByRole('button', { name: '重试' });
    const selector = screen.getByLabelText('翻译方案');
    const log = vi.spyOn(console, 'error').mockImplementation(() => {});
    onTestFinished(() => log.mockRestore());
    await fireEvent.change(selector, { target: { value: 'work' } });
    await vi.waitFor(() => expect(selector).toBeEnabled());
    expect(log.mock.calls).toEqual([['Failed to activate translation profile:', new Error('local only')]]);
    expect(selector).toHaveValue('default');
    expect(requests()).toHaveLength(1);
    await fireEvent.click(retry);
    expect(requests()).toHaveLength(2);
    expect(requests()[1][1]).toMatchObject({ profileId: 'default', apiBaseUrl: 'http://localhost:8787/v1' });
  });

  it('retries unchanged text using the configuration from the failed request', async () => {
    type Request = { text: string; targetLang: string; requestId: number };
    const requests: Request[] = [];
    invokeMock.mockImplementation(async (command: string, request?: Request) => {
      if (command === 'get_config') return baseConfig;
      if (command === 'translate_text' && request) requests.push(request);
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    triggerClipboardTranslation('Retry this text.', 1);
    await vi.waitFor(() => expect(requests).toHaveLength(1));
    emit('translation-error', { request_id: requests[0].requestId, message: 'Provider request timed out after 45s' });
    const retry = await screen.findByRole('button', { name: '重试' });
    emit('config-updated', { ...baseConfig, active_profile_id: 'japanese', target_lang: 'Japanese' });
    invokeMock.mockClear();
    await fireEvent.click(retry);

    expect(invokeMock).not.toHaveBeenCalledWith('get_config');
    expect(requests[1]).toMatchObject({ text: 'Retry this text.', targetLang: 'Chinese', profileId: 'default' });
  });

  it.each([
    ['selection', '打开仪表盘', true],
    ['copy', '打开仪表盘', true],
    ['selection', '服务设置', true],
    ['copy', '打开仪表盘', false],
  ] as const)('submits the corrected model once after automatic %s fails and the user opens %s (event received: %s)', async (channel, button, received) => {
    const fallback = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation(async (command: string) => {
      if (command !== 'open_translation_settings') return fallback(command);
    });
    activeConfig = {
      ...activeConfig, provider: 'compatible', api_base_url: 'http://localhost:8787/v1', api_key: '',
      desktop: { ...defaultDesktop(), mode: 'normal', selection: channel === 'selection' ? 'instant' : 'off' },
      aura_mode_enabled: channel === 'copy', model: 'bad-model',
    };
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    const text = 'Translate this line.\nKeep this one too.';
    const requests = () => invokeMock.mock.calls.filter(([cmd]) => cmd === 'translate_text').map(([, args]) => args);
    emit('automatic-translation', { text, config: activeConfig, token: 5, icon: false, automatic: true });
    await vi.waitFor(() => expect(requests()).toHaveLength(1));
    expect(requests()[0]).toMatchObject({ automatic: true, automaticToken: 5, model: 'bad-model' });
    emit('translation-error', { request_id: requests()[0].requestId, message: 'Model not found', http_status: 404 });
    await screen.findByRole('alert');
    const editor = screen.getByRole('textbox', { name: '原文' });
    expect(editor).toHaveValue(text);
    const draft = channel === 'copy' ? text + ' Edited.' : text;
    if (draft !== text) await fireEvent.input(editor, { target: { value: draft } });
    await fireEvent.click(screen.getByRole('button', { name: button }));
    expect(invokeMock.mock.calls.filter(([cmd]) => cmd === 'open_translation_settings')).toHaveLength(1);
    activeConfig = { ...activeConfig, model: 'corrected-model' };
    if (received) emit('config-updated', activeConfig);
    emit('show-existing-translation');
    await vi.waitFor(() => expect(editor).toHaveFocus());
    expect(editor).toHaveValue(draft);
    expect(editor).toBeEnabled();
    expect(requests()).toHaveLength(1);
    await fireEvent.click(screen.getByRole('button', { name: '翻译' }));
    await vi.waitFor(() => expect(requests()).toHaveLength(2));
    expect(requests()[1]).toMatchObject({
      text: draft, profileId: 'default', apiBaseUrl: 'http://localhost:8787/v1', model: 'corrected-model',
    });
    expect(requests()[1]).not.toHaveProperty('automatic');
  });

  it('keeps an automatic application profile when settings save a different global profile', async () => {
    const fallback = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation(async (command: string) => {
      if (command !== 'open_translation_settings') return fallback(command);
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    const config = {
      ...activeConfig, active_profile_id: 'work', provider: 'compatible', api_key: '',
      api_base_url: 'http://localhost:8787/v1', model: 'work-model',
    };
    emit('automatic-translation', { text: 'Work only.', config, token: 6, icon: false, automatic: true });
    const requests = () => invokeMock.mock.calls.filter(([cmd]) => cmd === 'translate_text');
    await vi.waitFor(() => expect(requests()).toHaveLength(1));
    emit('translation-error', { request_id: requests()[0][1].requestId, message: 'Not found', http_status: 404 });
    await fireEvent.click(await screen.findByRole('button', { name: '服务设置' }));
    activeConfig = { ...activeConfig, model: 'different-global-model' };
    emit('config-updated', activeConfig);
    emit('show-existing-translation');
    await tick();
    expect(screen.getByLabelText('翻译方案')).toHaveValue('work');
    await fireEvent.click(screen.getByRole('button', { name: '翻译' }));
    await vi.waitFor(() => expect(requests()).toHaveLength(2));
    expect(requests()[1][1]).toMatchObject({
      profileId: 'work', model: 'work-model', apiBaseUrl: 'http://localhost:8787/v1',
    });
  });

  it('opens provider settings from a configuration failure and sends the same source with the corrected model', async () => {
    type Request = { text: string; requestId: number; model: string };
    const requests: Request[] = [];
    let activeConfig = baseConfig;
    invokeMock.mockImplementation(async (command: string, request?: Request) => {
      if (command === 'get_config') return activeConfig;
      if (command === 'translate_text' && request) requests.push(request);
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    const source = 'Please translate the first line.\nKeep the second line too.';
    triggerClipboardTranslation(source, 1);
    await vi.waitFor(() => expect(requests).toHaveLength(1));
    emit('translation-error', {
      request_id: requests[0].requestId,
      message: '未找到翻译接口或模型。请检查 API 地址和模型。',
      http_status: 404,
    });

    const settings = await screen.findByRole('button', { name: '服务设置' });
    expect(screen.getByRole('textbox', { name: '原文' })).toBeEnabled();
    expect(screen.queryByRole('button', { name: '重试' })).not.toBeInTheDocument();
    await fireEvent.click(settings);
    expect(invokeMock).toHaveBeenCalledWith('open_translation_settings', { resumeDraft: true });
    expect(await screen.findByRole('textbox', { name: '原文' })).toHaveValue(source);
    expect(requests).toHaveLength(1);

    activeConfig = { ...baseConfig, model: 'corrected-model' };
    emit('show-existing-translation');
    const editor = screen.getByRole('textbox', { name: '原文' });
    await vi.waitFor(() => expect(editor).toHaveFocus());
    await fireEvent.click(screen.getByRole('button', { name: '翻译' }));
    expect(requests[1]).toMatchObject({ text: source, model: 'corrected-model' });
    expect(screen.queryByRole('button', { name: '服务设置' })).not.toBeInTheDocument();
  });

  it('does not send a draft after its pending profile read is cancelled', async () => {
    const pendingConfig: { resolve?: (config: typeof baseConfig) => void } = {};
    invokeMock.mockImplementation(async (command: string) => {
      if (command === 'get_config') return baseConfig;
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    emit('show-empty-translation');
    const editor = await screen.findByRole('textbox', { name: '原文' });
    invokeMock.mockImplementation(async (command: string) => {
      if (command === 'get_config') return new Promise((resolve) => { pendingConfig.resolve = resolve; });
    });
    await fireEvent.input(editor, { target: { value: 'Keep this draft.' } });
    await fireEvent.keyDown(editor, { key: 'Enter', ctrlKey: true });
    await fireEvent.click(screen.getByRole('button', { name: '取消翻译' }));
    expect(pendingConfig.resolve).toBeTypeOf('function');
    pendingConfig.resolve?.(baseConfig);
    await tick();

    expect(invokeMock).not.toHaveBeenCalledWith('translate_text', expect.anything());
    expect(editor).toHaveValue('Keep this draft.');
    expect(editor).not.toHaveAttribute('readonly');
  });

  it('lets a failed clipboard request be edited before retrying an incomplete translation', async () => {
    const requests: Array<{ text: string; requestId: number }> = [];
    invokeMock.mockImplementation(async (command: string, request?: (typeof requests)[number]) => {
      if (command === 'get_config') return baseConfig;
      if (command === 'translate_text' && request) requests.push(request);
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    const source = 'This draft is longer than the shorter text we will submit next.';
    triggerClipboardTranslation(source, 1);
    await vi.waitFor(() => expect(requests).toHaveLength(1));

    const requestId = requests[0].requestId;
    emit('translation-chunk', { request_id: requestId, content: '未完成的译文' });
    expect(await screen.findByTestId('translation-output')).toHaveTextContent('未完成的译文');
    emit('translation-error', {
      request_id: requestId,
      message: '服务商达到了输出长度上限，译文未完成。请缩短原文后重试。',
    });
    expect(await screen.findByRole('alert')).toHaveTextContent('请缩短原文后重试');
    expect(screen.queryByText('未完成的译文')).not.toBeInTheDocument();
    expect(screen.queryByTestId('copy-translation')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '重试' })).toBeEnabled();

    const editor = screen.getByRole('textbox', { name: '原文' });
    expect(editor).toHaveValue(source);
    expect(editor).not.toHaveAttribute('readonly');
    expect(requests).toHaveLength(1);
    await fireEvent.input(editor, { target: { value: 'A shorter draft.' } });
    await fireEvent.click(screen.getByRole('button', { name: '翻译' }));

    expect(requests.map(({ text }) => text)).toEqual([source, 'A shorter draft.']);
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    emit('translation-chunk', { request_id: requests[1].requestId, content: '完整译文。' });
    emit('translation-done', { request_id: requests[1].requestId });
    await fireEvent.click(await screen.findByRole('button', { name: '复制译文' }));
    expect(invokeMock).toHaveBeenCalledWith('copy_result_to_clipboard', { text: '完整译文。' });
  });

  it.each(['guest', 'provider'])('preserves the last complete %s result and draft after a failed correction', async (mode) => {
    const pending: {
      resolve?: (result: { translated_text: string }) => void;
      reject?: (error: { code: string }) => void;
    } = {};
    let requestId = 0;
    invokeMock.mockImplementation((command: string, args?: { requestId: number }) => {
      if (command === 'get_config') return Promise.resolve(baseConfig);
      if (command === 'guest_trial_translate') {
        return new Promise<{ translated_text: string }>((resolve, reject) => {
          pending.resolve = resolve;
          pending.reject = reject;
        });
      }
      if (command === 'translate_text' && args) requestId = args.requestId;
      return Promise.resolve(undefined);
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    if (mode === 'guest') emit('show-guest-trial', { available: true, max_characters: 500 });
    else emit('show-empty-translation');

    const firstEditor = await screen.findByRole('textbox', { name: '原文' });
    await fireEvent.input(firstEditor, { target: { value: 'The first draft.' } });
    await fireEvent.keyDown(firstEditor, { key: 'Enter', ctrlKey: true });
    function complete(text: string) {
      if (mode === 'guest') pending.resolve?.({ translated_text: text });
      else {
        emit('translation-chunk', { request_id: requestId, content: text });
        emit('translation-done', { request_id: requestId });
      }
    }
    complete('第一份草稿。');
    expect(await screen.findByText('第一份草稿。')).toBeInTheDocument();

    const correctedEditor = await screen.findByRole('textbox', { name: '原文' });
    await fireEvent.input(correctedEditor, { target: { value: 'The corrected draft.' } });
    await fireEvent.keyDown(correctedEditor, { key: 'Enter', ctrlKey: true });
    expect(screen.getByTestId('popup-loading-state')).toBeInTheDocument();
    expect(screen.getByText('第一份草稿。')).toBeInTheDocument();

    if (mode === 'guest') pending.reject?.({ code: 'rate_limited' });
    else emit('translation-error', { request_id: requestId, message: 'Provider request timed out after 45s' });
    await screen.findByRole('button', { name: '复制上次译文' });
    expect(screen.getByRole('alert')).toHaveTextContent(mode === 'guest' ? '试译过于频繁' : '服务商请求超时');

    const compactEditor = await screen.findByRole('textbox', { name: '原文' });
    expect(compactEditor).toHaveValue('The corrected draft.');
    await fireEvent.click(screen.getByRole('button', { name: '复制上次译文' }));
    expect(invokeMock).toHaveBeenCalledWith('copy_result_to_clipboard', { text: '第一份草稿。' });

    if (mode === 'guest') await fireEvent.keyDown(compactEditor, { key: 'Enter', ctrlKey: true });
    else await fireEvent.click(screen.getByRole('button', { name: '翻译' }));
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    complete('修正后的草稿。');
    expect(await screen.findByText('修正后的草稿。')).toBeInTheDocument();
    expect(screen.queryByText('第一份草稿。')).not.toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: '原文' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '复制译文' })).toBeInTheDocument();
    expect(screen.getByRole('region', { name: '译文' })).toBeInTheDocument();
  });

  it('starts a guest request only on submit, preserves a failed draft and copies from the bilingual result', async () => {
    let attempts = 0;
    invokeMock.mockImplementation(async (command: string) => {
      if (command === 'get_config') return { ...baseConfig, api_key: '', setup_completed: false };
      if (command === 'guest_trial_translate') {
        if (++attempts === 1) throw { code: 'rate_limited' };
        return { translated_text: '请在开会前发给我。' };
      }
    });
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    emit('show-guest-trial', { available: true, max_characters: 500 });

    const editor = await screen.findByRole('textbox', { name: '原文' });
    expect((editor as HTMLTextAreaElement).value).toContain('updated draft');
    expect(editor).toHaveAttribute('lang', '');
    expect(invokeMock).not.toHaveBeenCalledWith('guest_trial_translate', expect.anything());

    await fireEvent.input(editor, { target: { value: 'Send it before the meeting.' } });
    await fireEvent.keyDown(editor, { key: 'Enter', ctrlKey: true, isComposing: true });
    expect(attempts).toBe(0);
    await fireEvent.keyDown(editor, { key: 'Enter', ctrlKey: true });
    expect(await screen.findByTestId('guest-trial-error')).toHaveTextContent('试译过于频繁');
    expect(editor).toHaveValue('Send it before the meeting.');

    await fireEvent.click(screen.getByTestId('guest-trial-submit'));
    expect(await screen.findByTestId('translation-output')).toHaveTextContent('请在开会前发给我。');
    expect(screen.getByTestId('translation-output')).toHaveAttribute('lang', 'zh-Hans');
    expect(editor).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '新翻译' })).not.toBeInTheDocument();
    await fireEvent.keyDown(window, { key: 'n', ctrlKey: true });
    expect(invokeMock).not.toHaveBeenCalledWith('start_new_translation');
    expect(invokeMock.mock.calls.filter(([command]) => command === 'guest_trial_translate').at(-1)).toEqual(['guest_trial_translate', {
      text: 'Send it before the meeting.',
      sourceLang: 'auto',
      targetLang: 'Chinese',
    }]);
    await fireEvent.click(screen.getByTestId('copy-translation'));
    expect(await screen.findByRole('button', { name: '已复制' })).toBeInTheDocument();
    expect(invokeMock).toHaveBeenCalledWith('copy_result_to_clipboard', { text: '请在开会前发给我。' });

    expect(await screen.findByTestId('translation-source-input')).toHaveValue('Send it before the meeting.');
    await fireEvent.input(screen.getByTestId('translation-source-input'), { target: { value: 'An unsent edit' } });
    expect(screen.getByTestId('translation-output')).toHaveTextContent('请在开会前发给我。');

    expect(await screen.findByTestId('translation-source-input')).toHaveValue('An unsent edit');
    expect(attempts).toBe(2);

    const confirm = vi.spyOn(window, 'confirm').mockReturnValueOnce(false).mockReturnValueOnce(true);
    emit('show-existing-translation');
    expect(editor).toHaveValue('An unsent edit');
    emit('show-existing-translation');
    confirm.mockRestore();
    await vi.waitFor(() => expect(screen.getByTestId('translation-source-input')).toHaveValue(''));
    expect(screen.queryByTestId('guest-trial-submit')).not.toBeInTheDocument();
  });

  it('uses each automatic payload directly, cancels stale streams and never focuses or blocks the next one', async () => {
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    const config = { ...baseConfig, api_key: '', provider: 'compatible', model: 'local',
      active_profile_id: 'work', desktop: { ...defaultDesktop(), mode: 'normal' } };
    const dispatch = (text: string, token: number) =>
      emit('automatic-translation', { text, config, automatic: true, icon: false, token });
    dispatch('First', 2);
    await tick();
    dispatch('Second', 3);
    await tick();
    const requests = invokeMock.mock.calls.filter(([name]) => name === 'translate_text');
    expect(requests).toHaveLength(2);
    expect(requests[1][1]).toMatchObject({ automatic: true, automaticToken: 3, profileId: 'work', model: 'local' });
    expect(invokeMock).toHaveBeenCalledWith('cancel_translate', { requestId: requests[0][1].requestId });
    expect(invokeMock).not.toHaveBeenCalledWith('set_automatic_clipboard_blocked', expect.anything());
    const editor = screen.getByRole('textbox');
    expect(editor).not.toHaveFocus();
    emit('automatic-invalidated', 2);
    expect(invokeMock).not.toHaveBeenCalledWith('cancel_translate', { requestId: requests[1][1].requestId });
    emit('automatic-invalidated', 3);
    emit('translation-chunk', { request_id: requests[1][1].requestId, content: 'stale' });
    await tick();
    expect(screen.queryByText('stale')).toBeNull();
    await fireEvent.input(editor, { target: { value: 'Keep me' } });
    dispatch('Third', 4);
    expect(editor).toHaveValue('Keep me');
    expect(invokeMock.mock.calls.filter(([name]) => name === 'translate_text')).toHaveLength(2);
  });

  it('swaps a task locally and submits only on command with the new language pair', async () => {
    render(TranslationWindowView);
    await vi.waitFor(() => expect(invokeMock).toHaveBeenCalledWith('mark_ui_ready'));
    emit('show-empty-translation');
    await fireEvent.change(screen.getByLabelText('源语言'), { target: { value: 'English' } });
    const editor = screen.getByRole('textbox');
    await fireEvent.input(editor, { target: { value: 'Hello' } });
    await fireEvent.keyDown(editor, { key: 'Enter', ctrlKey: true });
    const first = invokeMock.mock.calls.find(([name]) => name === 'translate_text')![1];
    expect(first.sourceLang).toBe('English');
    emit('translation-chunk', { request_id: first.requestId, content: '你好' });
    emit('translation-done', { request_id: first.requestId });
    await tick();
    await fireEvent.click(screen.getByRole('button', { name: '交换语言与内容' }));
    expect(editor).toHaveValue('你好');
    expect(screen.getByTestId('translation-output')).toHaveTextContent('Hello');
    expect(invokeMock.mock.calls.filter(([name]) => name === 'translate_text')).toHaveLength(1);
    await fireEvent.keyDown(editor, { key: 'Enter', metaKey: true });
    expect(invokeMock).toHaveBeenCalledWith('translate_text', expect.objectContaining({
      sourceLang: 'Chinese', targetLang: 'English', text: '你好',
    }));
    expect(invokeMock).not.toHaveBeenCalledWith('save_config', expect.anything());
  });
});
