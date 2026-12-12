import { fireEvent, render, screen } from '@testing-library/svelte';
import { describe, expect, it, vi } from 'vitest';
import TranslationPopup from './TranslationPopup.svelte';
import { createDefaultAppConfig } from './appConfig';

function setup() {
  const props = {
    viewState: 'idle' as const, draftSourceText: 'Test', sourceText: '', translatedText: '',
    previousTranslatedText: '', sourceLang: 'auto', targetLang: 'Chinese', resultConfig: createDefaultAppConfig(),
    errorMessage: '', usage: null, hasDraftChanges: true, changedDirection: false, modelLabel: 'model',
    retryAttempt: null, profiles: [], activeProfileId: 'default', recentEntries: [], recentError: '',
    recentLoading: false, windowPinned: false, guest: false, canSubmit: true, maxCharacters: 500,
    ondraftsourcechange: vi.fn(), onlanguages: vi.fn(), ontranslatedraft: vi.fn(), onresetdraft: vi.fn(),
    onTogglePinned: vi.fn(), onretry: vi.fn(), oncancel: vi.fn(), ondismiss: vi.fn(), onprofilechange: vi.fn(),
    oncopyrecent: vi.fn(), onretryrecent: vi.fn(), oncopy: vi.fn().mockResolvedValue(true),
  };
  return { ...render(TranslationPopup, props), props };
}

describe('bilingual translation', () => {
  it('keeps the editor visible, labels earlier results and provides no paste-back action', async () => {
    const { rerender } = setup();
    const source = screen.getByRole('textbox', { name: '原文' });
    expect(source).toHaveValue('Test');
    await rerender({ viewState: 'result', translatedText: '测试' });
    expect(source).toBeInTheDocument();
    expect(screen.getByRole('region', { name: '上次译文' })).toHaveTextContent('测试');
    expect(screen.queryByRole('button', { name: /回填|粘贴译文/ })).toBeNull();
    expect(screen.getByTestId('window-drag-handle')).toHaveAttribute('data-tauri-drag-region');
  });

  it('disables unresolved swaps, allows fixed direction swaps and excludes auto as a destination', async () => {
    const { rerender, props } = setup();
    const swap = screen.getByRole('button', { name: '交换语言与内容' });
    expect(swap).toBeDisabled();
    expect(screen.getByLabelText('目标语言')).not.toHaveTextContent('自动检测');
    await rerender({ sourceLang: 'English' });
    await fireEvent.click(swap);
    expect(props.onlanguages).toHaveBeenCalledWith('Chinese', 'English', true);
    expect(props.ontranslatedraft).not.toHaveBeenCalled();
    await rerender({ targetLang: 'English' });
    expect(screen.getByRole('button', { name: '翻译' })).toBeDisabled();
    expect(screen.getByRole('alert')).toHaveTextContent('源语言和目标语言必须不同');
    await fireEvent.keyDown(screen.getByRole('textbox'), { key: 'Enter', ctrlKey: true });
    await fireEvent.keyDown(screen.getByRole('textbox'), { key: 'Enter', metaKey: true });
    expect(props.ontranslatedraft).not.toHaveBeenCalled();
  });

  it('submits only from the source without IME composition or key repeats', async () => {
    const { props, rerender } = setup();
    const input = screen.getByRole('textbox');
    const key = { key: 'Enter', ctrlKey: true };
    await fireEvent.keyDown(window, key);
    await fireEvent.keyDown(input, { ...key, repeat: true });
    await fireEvent.keyDown(input, { ...key, isComposing: true });
    await fireEvent.keyDown(input, { key: 'Enter', metaKey: true });
    await rerender({ viewState: 'loading' });
    await fireEvent.keyDown(input, key);
    expect(input).toHaveAttribute('readonly');
    expect(props.ontranslatedraft).toHaveBeenCalledOnce();
    await fireEvent.click(screen.getByRole('button', { name: '取消翻译' }));
    expect(props.oncancel).toHaveBeenCalledOnce();
  });

  it('counts Unicode characters for explicit guest submission and hides personal history', async () => {
    const { rerender } = setup();
    await rerender({ guest: true, draftSourceText: '🍵', maxCharacters: 1 });
    expect(screen.getByTestId('guest-trial-submit')).toBeEnabled();
    expect(screen.queryByTestId('recent-toggle-button')).toBeNull();
    await rerender({ draftSourceText: '🍵a' });
    expect(screen.getByTestId('guest-trial-submit')).toBeDisabled();
  });

  it.each([['compatible', '兼容接口'], ['mcp', 'MCP']] as const)('reveals %s details only on demand', async (provider, label) => {
    const { rerender } = setup();
    await rerender({ viewState: 'result', resultConfig: { ...createDefaultAppConfig(), provider }, translatedText: '测试' });
    expect(screen.queryByTestId('popup-context-details')).toBeNull();
    await fireEvent.click(screen.getByRole('button', { name: '翻译详情' }));
    expect(screen.getByTestId('popup-context-details')).toHaveTextContent(label);
  });

  it('shows copy feedback only after success and clears it on a new result', async () => {
    const { props, rerender } = setup();
    props.oncopy.mockResolvedValueOnce(false);
    await rerender({ viewState: 'result', translatedText: '测试' });
    const copy = screen.getByTestId('copy-translation');
    await fireEvent.click(copy);
    expect(copy).not.toHaveTextContent('已复制');
    await fireEvent.click(copy);
    expect(copy).toHaveTextContent('已复制');
    await rerender({ translatedText: '新结果' });
    expect(copy).not.toHaveTextContent('已复制');
  });
});
