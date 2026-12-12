import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {asDraft} from './dashboard';
import {createDefaultAppConfig} from './appConfig';
import HistoryList from './HistoryList.svelte';
import { stdioBinding, stdioLaunch, type TranslationHistoryEntry } from './translationHistory';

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
    expect(oncopy).toHaveBeenCalledWith(sampleEntry.id);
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
    expect(oncopy).toHaveBeenCalledWith(sampleEntry.id);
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

    await fireEvent.click(screen.getByTestId('history-toggle-entry-1'));
    await fireEvent.click(screen.getByTestId('history-retry-entry-1'));
    await fireEvent.click(screen.getByTestId('history-copy-entry-1'));
    await fireEvent.click(screen.getByTestId('history-delete-entry-1'));
    expect(ondelete).not.toHaveBeenCalled();
    await fireEvent.click(screen.getByTestId('confirm-delete-entry-1'));

    expect(onretry).toHaveBeenCalledWith('entry-1', true);
    expect(oncopy).toHaveBeenCalledWith(sampleEntry.id);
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

  it('resets only a language filter whose last matching entry disappeared', async () => {
    const japanese = { ...sampleEntry, source_lang: 'Japanese', source_text: 'Hello Japan', id: 'jp' };
    const duplicate = { ...sampleEntry, id: 'second' };
    const ondelete = vi.fn();
    const view = render(HistoryList, { entries: [sampleEntry, duplicate, japanese], ondelete });
    const language = screen.getByTestId('history-language-filter');
    const status = screen.getByTestId('history-status-filter');
    const search = screen.getByTestId('history-search');
    const pair = '["English","Chinese"]';
    await fireEvent.input(search, { target: { value: 'Hello' } });
    await fireEvent.change(status, { target: { value: 'success' } });
    await fireEvent.change(language, { target: { value: pair } });
    await view.rerender({ entries: [sampleEntry, japanese], ondelete });
    expect(language).toHaveValue(pair);
    expect(screen.queryByText('Hello Japan')).toBeNull();

    await fireEvent.click(screen.getByTestId('history-delete-entry-1'));
    await fireEvent.click(screen.getByTestId('confirm-delete-entry-1'));
    expect(ondelete).toHaveBeenCalledWith(sampleEntry.id);
    await view.rerender({ entries: [japanese], ondelete });
    expect(language).toHaveValue('all');
    expect(status).toHaveValue('success');
    expect(search).toHaveValue('Hello');
    expect(screen.getByTestId('history-list')).toHaveTextContent('Hello Japan');
  });

  it('shows the original provider and model in the retry tooltip', async () => {
    render(HistoryList, { entries: [sampleEntry] });

    await fireEvent.click(screen.getByTestId('history-toggle-entry-1'));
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

  it('uses the same ordered stdio fingerprint as the history store', async () => {
    const current = asDraft({ ...createDefaultAppConfig(), provider: 'mcp', api_base_url: 'stdio:node', model: 'translate' });
    current.recipe.args = ['a.js', '--private=synthetic'];
    current.recipe.env_name = 'FIXTURE_CREDENTIAL';
    expect(await stdioBinding(stdioLaunch(current)!)).toBe(
      'v1:8a0a687c77ad721602b14546f579f088a932823126124a54553bd507be117bf7',
    );
  });

  it('invalidates current replay when only the stdio arguments change during confirmation', async () => {
    Object.assign(HTMLDialogElement.prototype, {
      showModal(this: HTMLDialogElement) { this.setAttribute('open', ''); },
      close(this: HTMLDialogElement) { this.removeAttribute('open'); },
    });
    const current = asDraft({ ...createDefaultAppConfig(), provider: 'mcp', api_base_url: 'stdio:node' });
    current.recipe.args = ['b.js', '--private=synthetic'];
    const onretry = vi.fn();
    const view = render(HistoryList, { entries: [sampleEntry], current, onretry });
    await fireEvent.click(screen.getByTestId('history-toggle-entry-1'));
    await fireEvent.click(screen.getByText('当前方案重译'));
    expect(screen.getByRole('dialog')).not.toHaveTextContent('synthetic');
    const changed = asDraft(current);
    changed.recipe.args = ['c.js'];
    await view.rerender({ entries: [sampleEntry], current: changed, onretry });
    expect(screen.getByText('确认发送到当前方案')).toBeDisabled();
    expect(onretry).not.toHaveBeenCalled();
  });

  it('explains why a legacy stdio record cannot be replayed as the original', async () => {
    const onretry = vi.fn();
    const current = asDraft({ ...createDefaultAppConfig(), provider: 'mcp', api_base_url: 'stdio:node' });
    render(HistoryList, {
      entries: [{ ...sampleEntry, provider: 'mcp', api_base_url: 'stdio:node' }], current, onretry,
    });
    await fireEvent.click(screen.getByTestId('history-toggle-entry-1'));
    const original = screen.getByText('原方案重译');
    expect(original).toBeDisabled();
    await fireEvent.click(original);
    expect(onretry).not.toHaveBeenCalled();
    expect(screen.getByText(/无法核实原程序/)).toBeInTheDocument();
    expect(screen.getByText('当前方案重译')).toBeEnabled();
  });

  it.each(['not a host', 'https://example.invalid/?secret=hidden'])('disables replay to an invalid address %s', async (api_base_url) => {
    const current = asDraft(createDefaultAppConfig());
    const onretry = vi.fn();
    render(HistoryList, { entries: [{ ...sampleEntry, api_base_url }], current, onretry });
    await fireEvent.click(screen.getByTestId('history-toggle-entry-1'));
    expect(screen.getByText('原方案重译')).toBeDisabled();
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(onretry).not.toHaveBeenCalled();
  });

  it('blocks both cloud-marked models and non-local replay while local-only is active', async () => {
    const current = asDraft({
      ...createDefaultAppConfig(),
      provider: 'ollama',
      model: 'example:cloud',
      api_base_url: 'http://127.0.0.1:11434/v1',
    });
    current.desktop.local_only = true;
    const onretry = vi.fn();
    render(HistoryList, { entries: [sampleEntry], current, onretry });
    await fireEvent.click(screen.getByTestId('history-toggle-entry-1'));
    for (const label of ['原方案重译', '当前方案重译']) {
      const button = screen.getByRole('button', { name: label });
      expect(button).toBeDisabled();
      await fireEvent.click(button);
    }
    expect(onretry).not.toHaveBeenCalled();
  });

  it.each(['delete', 'switch'])('invalidates the open destination confirmation on %s', async (action) => {
    Object.assign(HTMLDialogElement.prototype, {
      showModal(this: HTMLDialogElement) { this.setAttribute('open', ''); },
      close(this: HTMLDialogElement) { this.removeAttribute('open'); },
    });
    const current = asDraft({ ...createDefaultAppConfig(), api_base_url: 'https://b.invalid' });
    const onretry = vi.fn();
    const view = render(HistoryList, { entries: [sampleEntry], current, onretry });
    await fireEvent.click(screen.getByTestId('history-toggle-entry-1'));
    await fireEvent.click(screen.getByText('原方案重译'));
    await view.rerender({
      current: action === 'switch' ? { ...current, api_base_url: 'https://c.invalid' } : current,
      entries: action === 'delete' ? [] : [sampleEntry], onretry,
    });
    await fireEvent.click(screen.getByText('确认发送到原方案'));
    expect(onretry).not.toHaveBeenCalled();
  });

  it('requires confirmation before replaying to a different destination', async () => {
    Object.assign(HTMLDialogElement.prototype, {
      showModal(this: HTMLDialogElement) {
        this.setAttribute('open', '');
      },
      close(this: HTMLDialogElement) {
        this.removeAttribute('open');
      },
    });
    const onretry = vi.fn();
    const current = asDraft({
      ...createDefaultAppConfig(),
      provider: 'compatible',
      api_base_url: 'http://localhost:1234/v1',
    });
    render(HistoryList, { entries: [sampleEntry], current, onretry });
    await fireEvent.click(screen.getByTestId('history-toggle-entry-1'));
    await fireEvent.click(screen.getByText('当前方案重译'));
    expect(onretry).not.toHaveBeenCalled();
    const dialog = screen.getByRole('dialog');
    expect(dialog).toHaveTextContent('api.deepseek.com');
    expect(dialog).toHaveTextContent('localhost:1234');
    await fireEvent.click(screen.getByText('确认发送到当前方案'));
    expect(onretry).toHaveBeenCalledWith('entry-1', false);
  });
});
