import { fireEvent, render, screen } from '@testing-library/svelte';
import { tick } from 'svelte';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import TranslationWindowView from './TranslationWindowView.svelte';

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

describe('translation window empty entry', () => {
  beforeEach(() => {
    registered = [];
    invokeMock.mockReset();
    listenMock.mockReset();
    closeRequestedMock.mockReset().mockResolvedValue(() => {});
    isVisibleMock.mockReset().mockResolvedValue(true);

    invokeMock.mockImplementation((command: string) => {
      switch (command) {
        case 'get_config':
          return Promise.resolve(baseConfig);
        case 'mark_ui_ready':
        case 'set_automatic_clipboard_blocked':
          return Promise.resolve(undefined);
        default:
          return Promise.reject(new Error(`unmocked command in test: ${command}`));
      }
    });

    listenMock.mockImplementation((event: string, handler: (payload: unknown) => void) => {
      registered.push({ event, handler });
      return Promise.resolve(() => {});
    });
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

  it('keeps an unsent comparison edit both collapsed and hidden when automatic clipboard events arrive', async () => {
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
    await fireEvent.click(await screen.findByRole('button', { name: '展开对照' }));
    await fireEvent.click(screen.getByRole('button', { name: '编辑原文' }));
    const editor = screen.getByRole('textbox', { name: '原文' });
    await fireEvent.input(editor, { target: { value: 'Keep this unsent edit.' } });
    await fireEvent.click(screen.getByRole('button', { name: '收起对照' }));
    expect(screen.queryByRole('textbox', { name: '原文' })).not.toBeInTheDocument();

    triggerAutomaticTranslation('Skip while the comparison is collapsed.', 15);
    await fireEvent.click(screen.getByRole('button', { name: '关闭翻译窗' }));
    triggerAutomaticTranslation('Skip while the window is hidden.', 16);
    expect(invokeMock).toHaveBeenCalledWith('release_request_reservation', { dispatchId: 15 });
    expect(invokeMock).toHaveBeenCalledWith('release_request_reservation', { dispatchId: 16 });
    expect(invokeMock.mock.calls.filter(([command]) => command === 'translate_text')).toHaveLength(1);
    expect(invokeMock).not.toHaveBeenCalledWith('cancel_translate', expect.anything());

    emit('show-existing-translation');
    await fireEvent.click(await screen.findByRole('button', { name: '展开对照' }));
    expect(await screen.findByRole('textbox', { name: '原文' })).toHaveValue('Keep this unsent edit.');
  });

  it('restores a dirty comparison draft, selection and scroll after returning from the compact result', async () => {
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

    await fireEvent.click(await screen.findByRole('button', { name: '展开对照' }));
    await fireEvent.click(screen.getByRole('button', { name: '编辑原文' }));
    const editor = screen.getByRole<HTMLTextAreaElement>('textbox', { name: '原文' });
    const draft = Array.from({ length: 60 }, (_, index) => `Draft line ${index + 1}.`).join('\n');
    await fireEvent.input(editor, { target: { value: draft } });
    editor.setSelectionRange(320, 342, 'backward');
    editor.scrollTop = 418;
    await fireEvent.click(screen.getByRole('button', { name: '收起对照' }));
    expect(screen.queryByRole('textbox', { name: '原文' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '复制译文' })).toBeInTheDocument();

    await fireEvent.click(screen.getByRole('button', { name: '展开对照' }));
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
      emit('trigger-translate-with-override', { text: 'Translate this deliberately.', config: baseConfig });
    } else {
      triggerClipboardTranslation('Translate this deliberately.', 1);
    }
    await vi.waitFor(() => expect(requests).toHaveLength(1));
    expect(screen.queryByRole('textbox', { name: '原文' })).not.toBeInTheDocument();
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

  it('focuses the empty editor and keeps it open after a failed translation', async () => {
    render(TranslationWindowView);
    await screen.findByTestId('popup-status-bar');
    await vi.waitFor(() => {
      expect(registered.some((entry) => entry.event === 'show-empty-translation')).toBe(true);
    });

    emit('show-empty-translation');

    const textarea = await screen.findByPlaceholderText('在这里输入或修改原文');
    await vi.waitFor(() => expect(textarea).toHaveFocus());
    const source = '  Hello world\n\n  ';
    await fireEvent.input(textarea, { target: { value: source } });

    // No api key in this fixture, so the request fails before it is dispatched.
    invokeMock.mockImplementation((command: string) => {
      if (command === 'get_config') return Promise.resolve({ ...baseConfig, api_key: '' });
      return Promise.resolve(undefined);
    });

    await fireEvent.click(screen.getByRole('button', { name: '翻译全文' }));

    // The composer must survive, otherwise the user has no way to correct the input.
    expect(await screen.findByPlaceholderText('在这里输入或修改原文')).toHaveValue(source);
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

    const editor = await screen.findByPlaceholderText<HTMLTextAreaElement>('在这里输入或修改原文');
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

  it('starts a blank personal translation from a result by button or shortcut and preserves unsent edits', async () => {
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
    await fireEvent.click(screen.getByRole('button', { name: '展开对照' }));
    await fireEvent.click(screen.getByRole('button', { name: '编辑原文' }));
    const edited = await screen.findByRole('textbox', { name: '原文' });
    await fireEvent.input(edited, { target: { value: 'An unsent edit.' } });
    await fireEvent.click(screen.getByRole('button', { name: '收起对照' }));
    expect(screen.queryByRole('button', { name: '新翻译' })).not.toBeInTheDocument();
    await fireEvent.keyDown(window, { key: 'n', ctrlKey: true });
    expect(invokeMock).not.toHaveBeenCalledWith('start_new_translation');
    await fireEvent.click(screen.getByRole('button', { name: '展开对照' }));
    expect(await screen.findByRole('textbox', { name: '原文' })).toHaveValue('An unsent edit.');
    await fireEvent.click(screen.getByRole('button', { name: '还原' }));
    await fireEvent.click(screen.getByRole('button', { name: '收起对照' }));

    await fireEvent.click(screen.getByRole('button', { name: '新翻译' }));
    const blank = await screen.findByRole('textbox', { name: '原文' });
    expect(blank).toHaveValue('');
    await vi.waitFor(() => expect(blank).toHaveFocus());
    expect(screen.queryByText('第一段。')).not.toBeInTheDocument();
    expect(submissions).toEqual(['First passage.']);
    expect(invokeMock).not.toHaveBeenCalledWith('read_translation_clipboard');

    await translate('Second passage.', '第二段。');
    await fireEvent.keyDown(window, { key: 'n', metaKey: true });
    expect(await screen.findByRole('textbox', { name: '原文' })).toHaveValue('');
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

  it.each([
    { name: 'fully clipped', resultTop: 133, expectedScroll: 93 },
    { name: 'partly visible', resultTop: 100, expectedScroll: 0 },
  ])('reveals the first streamed result only when $name', async ({ resultTop, expectedScroll }) => {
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

    const viewport = screen.getByTestId('popup-main-surface');
    const originalBounds = HTMLElement.prototype.getBoundingClientRect;
    const bounds = vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      if (this === viewport) return new DOMRect(0, 40, 392, 76);
      if (this.matches('.translation-output')) return new DOMRect(0, resultTop, 392, 26);
      return originalBounds.call(this);
    });

    try {
      const cancel = screen.getByRole('button', { name: '取消翻译' });
      emit('translation-chunk', { request_id: requestId, content: '\n  ' });
      await tick();
      expect(screen.getByTestId('popup-loading-state')).toBeInTheDocument();
      expect(screen.queryByTestId('translation-output')).not.toBeInTheDocument();
      expect(viewport.scrollTop).toBe(0);

      emit('translation-chunk', { request_id: requestId, content: '文件' });
      await vi.waitFor(() => expect(viewport.scrollTop).toBe(expectedScroll));
      expect(screen.getByTestId('translation-output').textContent).toBe('\n  文件');
      expect(editor).toHaveFocus();
      expect(screen.getByRole('button', { name: '取消翻译' })).toBe(cancel);

      viewport.scrollTop = 14;
      emit('translation-chunk', { request_id: requestId, content: '在我的桌上。' });
      await vi.waitFor(() => expect(screen.getByTestId('translation-output').textContent).toBe('\n  文件在我的桌上。'));
      expect(viewport.scrollTop).toBe(14);
    } finally {
      bounds.mockRestore();
    }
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
    await fireEvent.click(screen.getByRole('button', { name: '展开对照' }));
    await fireEvent.click(screen.getByRole('button', { name: '编辑原文' }));
    const editor = screen.getByRole('textbox', { name: '原文' });
    expect(editor).toHaveAttribute('lang', '');
    await fireEvent.input(editor, { target: { value: 'Texte modifié.' } });
    await fireEvent.keyDown(editor, { key: 'Enter', ctrlKey: true });

    await vi.waitFor(() => expect(requests[1]).toMatchObject({
      text: 'Texte modifié.', profileId: 'japanese', targetLang: 'Japanese', model: 'new-model',
    }));
    expect(screen.getByTestId('popup-context-row')).toHaveTextContent('日语');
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
    emit('trigger-translate-with-override', {
      text: source,
      config: { ...baseConfig, source_lang: 'Arabic', target_lang: 'English' },
    });
    await vi.waitFor(() => expect(requestId).toBeGreaterThan(0));
    emit('translation-chunk', { request_id: requestId, content: 'Please review the report.' });
    emit('translation-done', { request_id: requestId });

    const result = await screen.findByTestId('translation-output');
    expect(result).toHaveAttribute('lang', 'en');
    await fireEvent.click(screen.getByRole('button', { name: '展开对照' }));
    expect(screen.getByTestId('popup-source-panel')).toHaveAttribute('lang', 'ar');

    await fireEvent.click(screen.getByRole('button', { name: '编辑原文' }));
    const editor = screen.getByRole('textbox', { name: '原文' });
    expect(editor).toHaveValue(source);
    expect(editor).toHaveAttribute('lang', '');
    expect(screen.getByTestId('popup-context-row')).toHaveTextContent('日语');
    expect(screen.getByTestId('translation-output')).toHaveAttribute('lang', 'en');
    expect(screen.getByRole('heading', { name: '上次译文' })).toBeInTheDocument();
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

  it('opens provider settings from a compact configuration failure and sends the same source with the corrected model', async () => {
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
    expect(screen.getByRole('button', { name: '编辑原文' })).toBeEnabled();
    expect(screen.queryByRole('button', { name: '重试' })).not.toBeInTheDocument();
    await fireEvent.click(settings);
    expect(invokeMock).toHaveBeenCalledWith('open_translation_settings', { resumeDraft: true });
    expect(await screen.findByRole('textbox', { name: '原文' })).toHaveValue(source);
    expect(requests).toHaveLength(1);

    activeConfig = { ...baseConfig, model: 'corrected-model' };
    emit('show-existing-translation');
    const editor = screen.getByRole('textbox', { name: '原文' });
    await vi.waitFor(() => expect(editor).toHaveFocus());
    await fireEvent.click(screen.getByRole('button', { name: '重新翻译全文' }));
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

    await fireEvent.click(screen.getByRole('button', { name: '编辑原文' }));
    const editor = screen.getByRole('textbox', { name: '原文' });
    expect(editor).toHaveValue(source);
    expect(editor).toHaveFocus();
    expect(requests).toHaveLength(1);
    await fireEvent.input(editor, { target: { value: 'A shorter draft.' } });
    await fireEvent.click(screen.getByRole('button', { name: '重新翻译全文' }));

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
    await fireEvent.click(screen.getByRole('button', { name: '展开对照' }));
    await fireEvent.click(screen.getByRole('button', { name: '编辑原文' }));

    const correctedEditor = await screen.findByRole('textbox', { name: '原文' });
    await fireEvent.input(correctedEditor, { target: { value: 'The corrected draft.' } });
    await fireEvent.keyDown(correctedEditor, { key: 'Enter', ctrlKey: true });
    expect(screen.getByTestId('popup-loading-state')).toBeInTheDocument();
    expect(screen.getByText('第一份草稿。')).toBeInTheDocument();

    if (mode === 'guest') pending.reject?.({ code: 'rate_limited' });
    else emit('translation-error', { request_id: requestId, message: 'Provider request timed out after 45s' });
    await screen.findByRole('button', { name: '复制上次译文' });
    expect(screen.getByRole('alert')).toHaveTextContent(mode === 'guest' ? '试译过于频繁' : '服务商请求超时');
    await fireEvent.click(screen.getByRole('button', { name: '收起对照' }));

    const compactEditor = await screen.findByRole('textbox', { name: '原文' });
    expect(compactEditor).toHaveValue('The corrected draft.');
    expect(screen.queryByTestId('translation-comparison')).not.toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: '复制上次译文' }));
    expect(invokeMock).toHaveBeenCalledWith('copy_result_to_clipboard', { text: '第一份草稿。' });

    if (mode === 'guest') await fireEvent.keyDown(compactEditor, { key: 'Enter', ctrlKey: true });
    else await fireEvent.click(screen.getByRole('button', { name: '重新翻译全文' }));
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    complete('修正后的草稿。');
    expect(await screen.findByText('修正后的草稿。')).toBeInTheDocument();
    expect(screen.queryByText('第一份草稿。')).not.toBeInTheDocument();
    expect(screen.queryByRole('textbox', { name: '原文' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '复制译文' })).toBeInTheDocument();
    if (mode === 'provider') expect(screen.getByRole('region', { name: '译文' })).toHaveFocus();
  });

  it('starts a guest request only on submit, preserves a failed draft and copies from a compact result', async () => {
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
    expect(screen.queryByTestId('translation-source-input')).not.toBeInTheDocument();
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

    await fireEvent.click(screen.getByRole('button', { name: '展开对照' }));
    expect(screen.getByTestId('popup-source-panel')).toHaveTextContent('Send it before the meeting.');
    await fireEvent.click(screen.getByRole('button', { name: '编辑原文' }));
    expect(await screen.findByTestId('translation-source-input')).toHaveValue('Send it before the meeting.');
    await fireEvent.input(screen.getByTestId('translation-source-input'), { target: { value: 'An unsent edit' } });
    await fireEvent.click(screen.getByRole('button', { name: '收起对照' }));
    expect(screen.queryByTestId('translation-comparison')).not.toBeInTheDocument();
    expect(screen.getByTestId('translation-output')).toHaveTextContent('请在开会前发给我。');

    await fireEvent.click(screen.getByRole('button', { name: '展开对照' }));
    expect(await screen.findByTestId('translation-source-input')).toHaveValue('An unsent edit');
    expect(attempts).toBe(2);

    emit('show-existing-translation');
    await vi.waitFor(() => expect(screen.getByTestId('translation-source-input')).toHaveValue(''));
    expect(screen.queryByTestId('guest-trial-submit')).not.toBeInTheDocument();
  });
});
