import { fireEvent, render, screen } from '@testing-library/svelte';
import { describe, expect, it, vi } from 'vitest';
import TranslationPopup from './TranslationPopup.svelte';

function renderPopup(overrides: Record<string, unknown> = {}) {
  return render(TranslationPopup, {
    viewState: 'idle',
    sourceText: '',
    draftSourceText: '',
    sourceLangLabel: '',
    targetLangLabel: '',
    providerLabel: '',
    modelLabel: '',
    retryAttempt: null,
    translatedText: '',
    errorMessage: '',
    showComposer: false,
    hasDraftChanges: false,
    usage: null,
    windowPinned: false,
    ondraftsourcechange: vi.fn(),
    ontranslatedraft: vi.fn(),
    onresetdraft: vi.fn(),
    onTogglePinned: vi.fn(),
    onretry: vi.fn(),
    oncancel: vi.fn(),
    ondismiss: vi.fn(),
    oncopy: vi.fn(),
    ...overrides,
  });
}

describe('TranslationPopup', () => {
  it('renders the idle hint inside the shared operator surface', () => {
    renderPopup();

    expect(screen.getByTestId('popup-status-bar')).toBeInTheDocument();
    expect(screen.getByTestId('popup-main-surface')).toBeInTheDocument();
    expect(screen.getByTestId('popup-empty-state')).toBeInTheDocument();
  });

  it('keeps source text collapsed by default in result mode and reveals it on demand', async () => {
    const ontogglecomparison = vi.fn();
    const resultProps = {
      viewState: 'result',
      sourceText: 'Hello world',
      draftSourceText: 'Hello world',
      sourceLangLabel: '英语',
      targetLangLabel: '中文',
      providerLabel: 'DeepSeek',
      modelLabel: 'deepseek-chat',
      translatedText: '你好，世界',
      usage: {
        prompt_tokens: 9,
        completion_tokens: 6,
        total_tokens: 15,
      },
      ontogglecomparison,
    };
    const { rerender } = renderPopup(resultProps);

    // The translation is the visual subject: language, model, and token usage start collapsed
    // behind the details toggle rather than occupying the header.
    expect(screen.getByText('你好，世界')).toBeInTheDocument();
    expect(screen.queryByTestId('popup-context-details')).not.toBeInTheDocument();
    expect(screen.queryByTestId('popup-source-panel')).not.toBeInTheDocument();

    await fireEvent.click(screen.getByTestId('details-toggle-button'));
    expect(screen.getByTestId('popup-context-details')).toHaveTextContent('英语');
    expect(screen.getByTestId('popup-context-details')).toHaveTextContent('15 token');

    await fireEvent.click(screen.getByTestId('source-toggle-button'));

    expect(ontogglecomparison).toHaveBeenCalledOnce();
    await rerender({ comparisonOpen: true });
    expect(screen.getByRole('button', { name: '收起对照' })).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByTestId('popup-source-panel')).toHaveTextContent('Hello world');
    expect(screen.getByText('你好，世界')).toBeInTheDocument();
  });

  it('shows the next direction in the personal editor and keeps details tied to the actual result', async () => {
    const { rerender } = renderPopup({
      viewState: 'result',
      sourceText: 'Hello world',
      draftSourceText: 'Hello again',
      sourceLangLabel: '英语',
      targetLangLabel: '中文',
      draftDirection: '英语 → 日语',
      providerLabel: 'DeepSeek',
      modelLabel: 'deepseek-chat',
      translatedText: '你好，世界',
      showComposer: true,
      hasDraftChanges: true,
    });

    expect(screen.getByTestId('popup-context-row')).toHaveTextContent('英语 → 日语');
    await fireEvent.click(screen.getByTestId('details-toggle-button'));
    expect(screen.getByTestId('popup-context-details')).toHaveTextContent('英语 → 中文 · DeepSeek');
    expect(screen.getByTestId('popup-context-details')).not.toHaveTextContent('日语');

    await rerender({ viewState: 'streaming' });
    expect(screen.getByTestId('popup-context-row')).toHaveTextContent('英语 → 中文');

    await rerender({ viewState: 'result', showComposer: false });
    expect(screen.getByTestId('popup-context-row')).toHaveTextContent('英语 → 中文');

    await rerender({ viewState: 'idle', showComposer: true, guest: true });
    expect(screen.getByTestId('guest-trial-title')).toHaveTextContent('试译一段文字');
    expect(screen.queryByText('英语 → 日语')).not.toBeInTheDocument();
  });

  it('labels a result from the earlier source once and keeps copy feedback when the draft is restored', async () => {
    const oncopy = vi.fn();
    const { rerender } = renderPopup({
      viewState: 'result',
      sourceText: 'The library opens at eight.',
      draftSourceText: 'The library closes at five.',
      sourceLangLabel: '英语',
      targetLangLabel: '中文',
      draftDirection: '英语 → 日语',
      providerLabel: 'Ollama',
      modelLabel: 'example-model',
      translatedText: '图书馆早上八点开放。',
      showComposer: true,
      comparisonOpen: true,
      hasDraftChanges: true,
      oncopy,
    });

    expect(screen.getAllByRole('heading', { name: '上次译文' })).toHaveLength(1);
    expect(screen.queryByRole('heading', { name: '译文' })).not.toBeInTheDocument();
    expect(screen.getByTestId('translation-output')).toHaveTextContent('图书馆早上八点开放。');
    expect(screen.queryByTestId('previous-translation-output')).not.toBeInTheDocument();
    await fireEvent.click(screen.getByTestId('details-toggle-button'));
    expect(screen.getByTestId('popup-context-details')).toHaveTextContent('英语 → 中文 · Ollama');
    await fireEvent.click(screen.getByRole('button', { name: '复制上次译文' }));
    expect(oncopy).toHaveBeenCalledOnce();
    expect(screen.getByTestId('copy-translation')).toHaveTextContent('已复制');
    expect(screen.getByText('上次译文已复制到剪贴板')).toBeInTheDocument();

    await rerender({ comparisonOpen: false });
    expect(screen.getAllByRole('heading', { name: '上次译文' })).toHaveLength(1);
    expect(screen.getByTestId('popup-main-surface')).toHaveAccessibleName('原文和上次译文');
    expect(screen.getByTestId('copy-translation')).toHaveTextContent('已复制');

    await rerender({ hasDraftChanges: false, draftSourceText: 'The library opens at eight.' });
    expect(screen.queryByRole('heading', { name: '上次译文' })).not.toBeInTheDocument();
    expect(screen.getByTestId('popup-main-surface')).toHaveAccessibleName('原文和译文');
    expect(screen.getByTestId('copy-translation')).toHaveTextContent('已复制');
    expect(screen.getByText('上次译文已复制到剪贴板')).toBeInTheDocument();
    expect(oncopy).toHaveBeenCalledOnce();

    await rerender({ showComposer: false, hasDraftChanges: true, draftSourceText: 'The library closes at five.' });
    expect(screen.queryByRole('heading', { name: '上次译文' })).not.toBeInTheDocument();
    expect(screen.getByTestId('popup-main-surface')).toHaveAccessibleName('译文');
  });

  it('shows pin state and exposes result actions from the action rail', async () => {
    const onTogglePinned = vi.fn();
    const oncopy = vi.fn();

    renderPopup({
      viewState: 'result',
      sourceText: 'Copy this result',
      draftSourceText: 'Copy this result',
      sourceLangLabel: '英语',
      targetLangLabel: '中文',
      providerLabel: 'DeepSeek',
      modelLabel: 'deepseek-chat',
      translatedText: '请复制这条翻译结果',
      windowPinned: false,
      onTogglePinned,
      oncopy,
    });

    const pinButton = screen.getByRole('button', { name: '固定' });
    expect(pinButton).toHaveAttribute('aria-pressed', 'false');

    await fireEvent.click(pinButton);
    expect(onTogglePinned).toHaveBeenCalledWith(true);

    expect(screen.getByTestId('popup-result-actions')).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: /复制译文/ }));
    expect(oncopy).toHaveBeenCalledTimes(1);
  });

  it('does not render a paste-back action in result mode', () => {
    renderPopup({
      viewState: 'result',
      sourceText: 'Copy this result',
      draftSourceText: 'Copy this result',
      sourceLangLabel: '鑻辫',
      targetLangLabel: '涓枃',
      providerLabel: 'DeepSeek',
      modelLabel: 'deepseek-chat',
      translatedText: 'Translated result',
    });

    expect(screen.queryByRole('button', { name: /回填/ })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: /复制译文/ })).toBeInTheDocument();
  });

  it('shows the cross-platform composer shortcut hint', () => {
    renderPopup({
      draftSourceText: 'Original text',
      showComposer: true,
      windowPinned: true,
    });

    expect(screen.getByText(/Cmd\/Ctrl\+Enter/)).toBeInTheDocument();
  });

  it('keeps an error and retry visible without adding a row to the shortest fixed editor', () => {
    vi.stubGlobal('innerHeight', 156);
    try {
      renderPopup({
        viewState: 'error',
        sourceText: 'Original text',
        draftSourceText: 'Original text',
        errorMessage: '服务商拒绝了本次请求。',
        showComposer: true,
        windowPinned: true,
        keepWindowHeight: true,
      });

      expect(screen.getByTestId('popup-status-bar')).toContainElement(screen.getByRole('alert'));
      expect(screen.getByRole('textbox', { name: '原文' })).toHaveValue('Original text');
      expect(screen.getByTestId('popup-result-actions')).toContainElement(
        screen.getByRole('button', { name: '重新翻译全文' }),
      );
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('reuses the shared surface for loading and streaming states', () => {
    const { rerender } = renderPopup({
      viewState: 'loading',
      sourceText: 'Loading text',
      draftSourceText: 'Loading text',
    });

    expect(screen.getByTestId('popup-main-surface')).toBeInTheDocument();
    expect(screen.getByTestId('popup-loading-state')).toBeInTheDocument();

    rerender({
      viewState: 'streaming',
      sourceText: 'Loading text',
      draftSourceText: 'Loading text',
      sourceLangLabel: '英语',
      targetLangLabel: '中文',
      providerLabel: 'DeepSeek',
      modelLabel: 'deepseek-chat',
      retryAttempt: null,
      translatedText: '正在输出',
      errorMessage: '',
      showComposer: false,
      hasDraftChanges: false,
      usage: null,
      windowPinned: false,
      ondraftsourcechange: vi.fn(),
      ontranslatedraft: vi.fn(),
      onresetdraft: vi.fn(),
      onTogglePinned: vi.fn(),
      onretry: vi.fn(),
      oncancel: vi.fn(),
      ondismiss: vi.fn(),
      oncopy: vi.fn(),
    });

    expect(screen.getByTestId('popup-main-surface')).toBeInTheDocument();
    expect(screen.getByText('正在输出')).toBeInTheDocument();
  });

  it('keeps the previous translation and its actions available while retrying and after an error', async () => {
    const oncopy = vi.fn();
    const { rerender } = renderPopup({
      viewState: 'loading',
      sourceText: 'Previous source',
      draftSourceText: 'Replacement source',
      previousTranslatedText: '已经完成的译文',
      guest: true,
      showComposer: true,
      oncopy,
      ontogglecomparison: vi.fn(),
    });

    expect(screen.getByTestId('popup-loading-state')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: '上次译文' })).toBeInTheDocument();
    expect(screen.getByTestId('previous-translation-output')).toHaveTextContent('已经完成的译文');
    expect(screen.getByRole('button', { name: '展开对照' })).toBeEnabled();

    await rerender({ comparisonOpen: true });
    expect(screen.getAllByRole('heading', { name: '上次译文' })).toHaveLength(1);
    expect(screen.queryByRole('heading', { name: '译文' })).not.toBeInTheDocument();

    await rerender({ viewState: 'error', errorMessage: '试译超时' });
    expect(screen.getByRole('alert')).toHaveTextContent('试译超时');
    expect(screen.getByRole('textbox', { name: '原文' })).toHaveValue('Replacement source');
    await fireEvent.click(screen.getByRole('button', { name: '复制上次译文' }));
    expect(oncopy).toHaveBeenCalledOnce();
    expect(await screen.findByText('上次译文已复制到剪贴板')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '复制上次译文' })).toBeInTheDocument();

    await rerender({ viewState: 'result', translatedText: '已经完成的译文', previousTranslatedText: '' });
    expect(screen.queryByTestId('previous-translation-output')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '复制译文' })).toBeInTheDocument();

    await rerender({ hasDraftChanges: true });
    expect(screen.getAllByRole('heading', { name: '上次译文' })).toHaveLength(1);
    expect(screen.getByRole('button', { name: '复制上次译文' })).toBeInTheDocument();
  });

  it('exposes the keyboard scroll target for compact, wide, and stacked results', async () => {
    vi.stubGlobal('innerWidth', 672);
    try {
      const { rerender } = renderPopup({ viewState: 'result', translatedText: '可用键盘阅读的译文' });
      const outerScroll = screen.getByTestId('popup-main-surface');
      expect(outerScroll).toHaveAttribute('data-translation-result-focus');
      expect(outerScroll).toHaveAccessibleName('译文');
      expect(outerScroll).toHaveAttribute('tabindex', '0');

      await rerender({ comparisonOpen: true });
      expect(outerScroll).not.toHaveAttribute('data-translation-result-focus');
      const resultPane = screen.getByRole('region', { name: '译文' });
      expect(resultPane).toHaveAttribute('data-translation-result-focus');
      expect(resultPane).toHaveAttribute('tabindex', '0');

      vi.stubGlobal('innerWidth', 520);
      await fireEvent.resize(window);
      expect(resultPane).not.toHaveAttribute('data-translation-result-focus');
      expect(outerScroll).not.toHaveAttribute('data-translation-result-focus');
      expect(outerScroll).toHaveAccessibleName('原文和译文');
      expect(outerScroll).toHaveAttribute('tabindex', '0');
      const resultHeading = screen.getByRole('heading', { name: '译文' });
      expect(resultHeading).toHaveAttribute('data-translation-result-focus', 'reveal');
      expect(resultHeading).toHaveAttribute('tabindex', '-1');
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('shows a pinned draft composer with translate and reset actions', async () => {
    const ondraftsourcechange = vi.fn();
    const ontranslatedraft = vi.fn();
    const onresetdraft = vi.fn();

    renderPopup({
      viewState: 'result',
      sourceText: 'Original text',
      draftSourceText: 'Edited text',
      sourceLangLabel: '英语',
      targetLangLabel: '中文',
      providerLabel: 'DeepSeek',
      modelLabel: 'deepseek-chat',
      translatedText: '编辑后的翻译',
      showComposer: true,
      hasDraftChanges: true,
      windowPinned: true,
      ondraftsourcechange,
      ontranslatedraft,
      onresetdraft,
    });

    await fireEvent.input(screen.getByPlaceholderText(/在这里输入或修改原文/), {
      target: { value: 'Edited again' },
    });
    expect(ondraftsourcechange).toHaveBeenCalledWith('Edited again');

    const submit = screen.getByRole('button', { name: /重新翻译全文/ });
    expect(screen.getByTestId('popup-result-actions')).toContainElement(submit);
    expect(submit).toHaveAttribute('aria-keyshortcuts', 'Control+Enter Meta+Enter');
    expect(screen.getByTestId('popup-result-actions')).toContainElement(screen.getByTestId('copy-translation'));
    await fireEvent.click(submit);
    expect(ontranslatedraft).toHaveBeenCalledTimes(1);

    await fireEvent.click(screen.getByRole('button', { name: /还原/ }));
    expect(onresetdraft).toHaveBeenCalledTimes(1);
  });
});
