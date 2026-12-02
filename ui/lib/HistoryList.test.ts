import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import HistoryList from './HistoryList.svelte';
import type { TranslationHistoryEntry } from './translationHistory';

const sampleEntry: TranslationHistoryEntry = {
  id: 'entry-1',
  source_text: 'Hello world',
  translated_text: '你好世界',
  error_message: null,
  source_lang: 'English',
  target_lang: 'Chinese',
  provider: 'deepseek',
  model: 'deepseek-chat',
  api_base_url: 'https://api.deepseek.com',
  profile_id: 'default',
  usage: { prompt_tokens: 5, completion_tokens: 4, total_tokens: 9 },
  status: 'success',
  created_at_ms: Date.UTC(2026, 0, 1, 12, 0, 0),
};

describe('HistoryList operator log view', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('hides the Clear all button when there are no entries', () => {
    render(HistoryList, {
      entries: [],
    });

    expect(screen.queryByTestId('clear-all-button')).not.toBeInTheDocument();
    expect(screen.queryByTestId('clear-confirm-group')).not.toBeInTheDocument();
  });

  it('shows summary rows first and keeps details collapsed by default', () => {
    render(HistoryList, {
      entries: [sampleEntry],
    });

    expect(screen.getByTestId('history-list')).toHaveTextContent('DeepSeek');
    expect(screen.getByTestId('history-list')).toHaveTextContent('英语');
    expect(screen.queryByTestId('history-details-entry-1')).not.toBeInTheDocument();
  });

  it('reveals and hides details through the row toggle', async () => {
    render(HistoryList, {
      entries: [sampleEntry],
    });

    await fireEvent.click(screen.getByTestId('history-toggle-entry-1'));
    expect(screen.getByTestId('history-details-entry-1')).toHaveTextContent('Hello world');
    expect(screen.getByTestId('history-details-entry-1')).toHaveTextContent('你好世界');

    await fireEvent.click(screen.getByTestId('history-toggle-entry-1'));
    expect(screen.queryByTestId('history-details-entry-1')).not.toBeInTheDocument();
  });

  it('bounds the preview without splitting an emoji or shortening search and actions', async () => {
    const prefix = 'ع'.repeat(239);
    const source = `${prefix}📖 مذكرة المتابعة`;
    const translation = 'Follow-up notes\n'.repeat(100);
    const oncopy = vi.fn();
    const onretry = vi.fn();
    render(HistoryList, {
      entries: [{ ...sampleEntry, source_text: source, translated_text: translation, source_lang: 'Arabic' }],
      oncopy,
      onretry,
    });

    expect(screen.getByText(`${prefix}…`)).toHaveAttribute('dir', 'auto');
    expect(screen.queryByText(source)).not.toBeInTheDocument();

    await fireEvent.input(screen.getByTestId('history-search'), { target: { value: 'مذكرة' } });
    await fireEvent.click(screen.getByTestId('history-toggle-entry-1'));
    expect(within(screen.getByTestId('history-details-entry-1')).getByText(source)).toBeInTheDocument();

    await fireEvent.click(screen.getByTestId('history-copy-entry-1'));
    expect(oncopy).toHaveBeenCalledWith(translation);
    await fireEvent.click(screen.getByTestId('history-retry-entry-1'));
    expect(onretry).toHaveBeenCalledWith('entry-1', true);
  });

  it('uses the stored languages and keeps multilingual text exact when copied', async () => {
    const source = 'يرجى مراجعة التقرير (PR-42).';
    const result = 'Check the report (PR-42).\nثم أرسل النتيجة.';
    const oncopy = vi.fn();
    render(HistoryList, {
      entries: [{
        ...sampleEntry,
        source_text: source,
        translated_text: result,
        source_lang: 'Arabic',
        target_lang: 'English',
      }],
      oncopy,
    });

    const preview = screen.getByText(source);
    expect(preview).toHaveAttribute('lang', 'ar');
    expect(preview).toHaveAttribute('dir', 'auto');
    expect(preview).toHaveClass('select-text');

    await fireEvent.click(screen.getByTestId('history-toggle-entry-1'));
    const details = within(screen.getByTestId('history-details-entry-1'));
    const original = details.getByText(source);
    const translation = details.getByText('Check the report (PR-42). ثم أرسل النتيجة.');
    expect(original).toHaveAttribute('lang', 'ar');
    expect(translation).toHaveAttribute('lang', 'en');
    for (const passage of [original, translation]) {
      expect(passage).toHaveAttribute('dir', 'auto');
      expect(passage).toHaveClass('aura-passage', 'wrap-anywhere');
    }

    await fireEvent.click(screen.getByTestId('history-copy-entry-1'));
    expect(oncopy).toHaveBeenCalledWith(result);
  });

  it('marks automatic and unmapped languages unknown and keeps the error in the interface language', async () => {
    const errorMessage = '服务商提前中断了翻译。';
    render(HistoryList, {
      entries: [
        { ...sampleEntry, source_lang: 'auto', target_lang: 'Legacy Unknown' },
        {
          ...sampleEntry,
          id: 'error-entry',
          target_lang: 'Arabic',
          status: 'error',
          translated_text: '',
          error_message: errorMessage,
        },
      ],
    });

    await fireEvent.click(screen.getByTestId('history-toggle-entry-1'));
    const details = within(screen.getByTestId('history-details-entry-1'));
    expect(details.getByText(sampleEntry.source_text)).toHaveAttribute('lang', '');
    expect(details.getByText(sampleEntry.translated_text)).toHaveAttribute('lang', '');
    expect(screen.getByTestId('history-list')).toHaveTextContent('Legacy Unknown');

    await fireEvent.click(screen.getByTestId('history-toggle-error-entry'));
    const error = screen.getByText(errorMessage);
    expect(error).not.toHaveAttribute('lang');
    expect(error).not.toHaveAttribute('dir', 'auto');
  });

  it('keeps row actions available from the summary line', async () => {
    const onretry = vi.fn();
    const oncopy = vi.fn();
    const ondelete = vi.fn();

    render(HistoryList, {
      entries: [sampleEntry],
      onretry,
      oncopy,
      ondelete,
    });

    await fireEvent.click(screen.getByTestId('history-retry-entry-1'));
    await fireEvent.click(screen.getByTestId('history-copy-entry-1'));
    await fireEvent.click(screen.getByTestId('history-delete-entry-1'));

    expect(onretry).toHaveBeenCalledWith('entry-1', true);
    expect(oncopy).toHaveBeenCalledWith('你好世界');
    expect(ondelete).toHaveBeenCalledWith('entry-1');
  });

  it('filters entries by text, status, and language pair', async () => {
    const errorEntry: TranslationHistoryEntry = {
      ...sampleEntry,
      id: 'entry-2',
      source_text: 'Goodbye',
      translated_text: '',
      error_message: 'Network error',
      source_lang: 'Japanese',
      target_lang: 'English',
      status: 'error',
    };
    render(HistoryList, { entries: [sampleEntry, errorEntry] });

    await fireEvent.input(screen.getByTestId('history-search'), {
      target: { value: 'hello' },
    });
    expect(screen.getByTestId('history-list')).toHaveTextContent('Hello world');
    expect(screen.getByTestId('history-list')).not.toHaveTextContent('Goodbye');

    await fireEvent.input(screen.getByTestId('history-search'), { target: { value: '' } });
    await fireEvent.change(screen.getByTestId('history-status-filter'), {
      target: { value: 'error' },
    });
    expect(screen.getByTestId('history-list')).toHaveTextContent('Goodbye');
    expect(screen.getByTestId('history-list')).not.toHaveTextContent('Hello world');

    await fireEvent.change(screen.getByTestId('history-language-filter'), {
      target: { value: '["English","Chinese"]' },
    });
    expect(screen.getByTestId('history-no-results')).toBeInTheDocument();
  });

  it('shows the original provider and model in the retry tooltip', () => {
    render(HistoryList, { entries: [sampleEntry] });

    expect(screen.getByTestId('history-retry-entry-1')).toHaveAttribute(
      'title',
      '使用原始配置重试：DeepSeek · deepseek-chat',
    );
  });

  it('calls onclear only when the user confirms', async () => {
    const onclear = vi.fn();
    render(HistoryList, {
      entries: [sampleEntry],
      onclear,
    });

    await fireEvent.click(screen.getByTestId('clear-all-button'));
    expect(onclear).not.toHaveBeenCalled();

    await fireEvent.click(screen.getByTestId('clear-confirm-commit'));
    expect(onclear).toHaveBeenCalledTimes(1);
  });

  it('cancels clear confirmation and restores the default action', async () => {
    const onclear = vi.fn();
    render(HistoryList, {
      entries: [sampleEntry],
      onclear,
    });

    await fireEvent.click(screen.getByTestId('clear-all-button'));
    await fireEvent.click(screen.getByTestId('clear-confirm-cancel'));

    expect(onclear).not.toHaveBeenCalled();
    expect(screen.getByTestId('clear-all-button')).toBeInTheDocument();
  });

  it('auto-resets clear confirmation after the timeout', async () => {
    render(HistoryList, {
      entries: [sampleEntry],
      onclear: vi.fn(),
    });

    await fireEvent.click(screen.getByTestId('clear-all-button'));
    vi.advanceTimersByTime(5000);

    await waitFor(() => {
      expect(screen.queryByTestId('clear-confirm-group')).not.toBeInTheDocument();
    });
    expect(screen.getByTestId('clear-all-button')).toBeInTheDocument();
  });
});
