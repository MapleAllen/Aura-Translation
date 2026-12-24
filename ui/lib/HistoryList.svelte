<script lang="ts">
  import { systemMessage, tr } from './i18n.svelte';
  import { languageTag, languageLabel } from './languages';
  import {
    formatHistoryTimestamp,
    formatTokenCount,
    replayBlocked,
    unverifiedStdio,
    type TranslationHistoryEntry,
  } from './translationHistory';

  import { icons } from './dashboardArt';
  import HistoryReplayDialog from './HistoryReplayDialog.svelte';
  import { destination, validAddress, type Draft } from './dashboard';
  import type { TranslationProfilesStore } from './translationProfiles';
  let deleting = $state('');
  let replay: HistoryReplayDialog;
  type Props = {
    current?: Draft;
    profiles?: TranslationProfilesStore | null;
    entries: TranslationHistoryEntry[];
    oncopy?: (entryId: string) => void;
    onretry?: (entryId: string, retryWithOriginal: boolean) => void;
    ondelete?: (entryId: string) => void;
    onclear?: () => void;
  };

  let { current, profiles, entries, oncopy, onretry, ondelete, onclear }: Props = $props();

  const profileName = (entry: TranslationHistoryEntry) =>
    profiles?.profiles.find((p) => p.id === entry.profile_id)?.name ?? entry.profile_id ?? '';
  const CLEAR_CONFIRM_TIMEOUT_MS = 5000;
  const PREVIEW_LIMIT = 240;
  let confirmingClear = $state(false);
  let expandedEntryId = $state<string | null>(null);
  let searchQuery = $state('');
  let statusFilter = $state<'all' | 'success' | 'error'>('all');
  let languagePairFilter = $state('all');
  let clearConfirmTimer: ReturnType<typeof setTimeout> | null = null;

  const languagePairs = $derived.by(() => {
    const pairs = new Map<string, string>();
    for (const entry of entries) {
      const key = JSON.stringify([entry.source_lang, entry.target_lang]);
      pairs.set(key, `${languageLabel(entry.source_lang)} → ${languageLabel(entry.target_lang)}`);
    }
    return Array.from(pairs.entries());
  });

  const filteredEntries = $derived.by(() => {
    const query = searchQuery.trim().toLocaleLowerCase();
    return entries.filter((entry) => {
      const pairKey = JSON.stringify([entry.source_lang, entry.target_lang]);
      const matchesText =
        !query ||
        entry.source_text.toLocaleLowerCase().includes(query) ||
        entry.translated_text.toLocaleLowerCase().includes(query) ||
        profileName(entry).toLocaleLowerCase().includes(query);
      const matchesStatus = statusFilter === 'all' || entry.status === statusFilter;
      const matchesPair = languagePairFilter === 'all' || pairKey === languagePairFilter;
      return matchesText && matchesStatus && matchesPair;
    });
  });

  function clearClearConfirmTimer() {
    if (clearConfirmTimer !== null) {
      clearTimeout(clearConfirmTimer);
      clearConfirmTimer = null;
    }
  }

  function enterClearConfirm() {
    clearClearConfirmTimer();
    confirmingClear = true;
    clearConfirmTimer = setTimeout(() => {
      confirmingClear = false;
      clearConfirmTimer = null;
    }, CLEAR_CONFIRM_TIMEOUT_MS);
  }

  function cancelClearConfirm() {
    clearClearConfirmTimer();
    confirmingClear = false;
  }

  function commitClear() {
    clearClearConfirmTimer();
    confirmingClear = false;
    searchQuery = '';
    statusFilter = 'all';
    languagePairFilter = 'all';
    onclear?.();
  }

  function toggleDetails(entryId: string) {
    expandedEntryId = expandedEntryId === entryId ? null : entryId;
  }

  function sourcePreview(text: string): string {
    if (text.length <= PREVIEW_LIMIT) return text;

    const lastCodeUnit = text.charCodeAt(PREVIEW_LIMIT - 1);
    const endsWithHighSurrogate = lastCodeUnit >= 0xd800 && lastCodeUnit <= 0xdbff;
    const end = endsWithHighSurrogate ? PREVIEW_LIMIT - 1 : PREVIEW_LIMIT;
    return `${text.slice(0, end)}…`;
  }

  function providerLabel(provider: string) {
    switch (provider) {
      case 'deepseek':
        return 'DeepSeek';
      case 'dsh':
        return 'DeepSeek Harness';
      case 'openrouter':
        return 'OpenRouter';
      case 'ollama':
        return 'Ollama';
      default:
        return provider;
    }
  }


  $effect(() => {
    if (entries.length === 0) {
      searchQuery = '';
      statusFilter = 'all';
    }
    if (languagePairFilter !== 'all' && !languagePairs.some(([key]) => key === languagePairFilter)) {
      languagePairFilter = 'all';
    }
  });

  $effect(() => {
    return () => clearClearConfirmTimer();
  });
</script>

<HistoryReplayDialog bind:this={replay} {current} {entries} {onretry} />
{#if entries.length}
  <div class="flex wrap history-filters">
    <input
      type="search"
      aria-label={tr('搜索历史')}
      class="grow"
      placeholder={tr('搜索原文、译文或方案')}
      data-testid="history-search"
      bind:value={searchQuery}
    />
    <select aria-label={tr('状态')} data-testid="history-status-filter" bind:value={statusFilter}>
      <option value="all">{tr('全部状态')}</option><option value="success">{tr('成功')}</option><option value="error">
        {tr('失败')}
      </option>
    </select>
    <select aria-label={tr('语言对')} data-testid="history-language-filter" bind:value={languagePairFilter}>
      <option value="all">{tr('全部语言对')}</option>{#each languagePairs as [value, label]}<option {value}>
          {label}
        </option>{/each}
    </select>
    {#if confirmingClear}<div class="flex" data-testid="clear-confirm-group">
        <button class="danger" data-testid="clear-confirm-commit" onclick={commitClear}>{tr('确认清空全部')}</button>
        <button class="btn" data-testid="clear-confirm-cancel" onclick={cancelClearConfirm}>{tr('取消')}</button>
      </div>
    {:else}<button class="danger" data-testid="clear-all-button" onclick={enterClearConfirm}>
        {tr('清空历史')}
      </button>{/if}
  </div>{/if}
{#if !entries.length}<p class="panel empty" data-testid="history-empty">{tr('暂无翻译历史')}</p>
{:else if !filteredEntries.length}<p class="panel empty" data-testid="history-no-results">
    {tr('没有符合当前筛选条件的历史记录。')}
  </p>
{:else}
  <div class="panel" data-testid="history-list">
    {#each filteredEntries as entry (entry.id)}
      <article>
        <div class="entry">
          <span class="tag">{languageLabel(entry.source_lang)} → {languageLabel(entry.target_lang)}</span>
          <button
            class="grow"
            data-testid={'history-toggle-' + entry.id}
            aria-expanded={expandedEntryId === entry.id}
            onclick={() => toggleDetails(entry.id)}
          >
            <span class="cut select-text" lang={languageTag(entry.source_lang)} dir="auto">
              {sourcePreview(entry.source_text)}
            </span>
            <small>
              {entry.status === 'success' ? sourcePreview(entry.translated_text) : tr('失败')} · {profileName(entry)}
              · {providerLabel(entry.provider)} · {entry.model}
            </small>
          </button>
          <time title={formatHistoryTimestamp(entry.created_at_ms)}>
            {new Date(entry.created_at_ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}
          </time>
          {#if entry.translated_text}<button
              class="icon"
              aria-label={tr('复制译文')}
              data-testid={'history-copy-' + entry.id}
              onclick={() => oncopy?.(entry.id)}
            >
              <svg class="ico" viewBox="0 0 24 24" aria-hidden="true">{@html icons.copy}</svg>
            </button>{/if}
          <button
            class="icon"
            aria-label={tr('删除记录')}
            data-testid={'history-delete-' + entry.id}
            onclick={() => (deleting = entry.id)}
          >
            <svg class="ico" viewBox="0 0 24 24" aria-hidden="true">{@html icons['trash-2']}</svg>
          </button>
        </div>
        {#if deleting === entry.id}<div class="flex wrap">
            <button
              class="danger"
              data-testid={'confirm-delete-' + entry.id}
              onclick={() => {
                deleting = '';
                ondelete?.(entry.id);
              }}
            >
              {tr('确认删除此记录')}
            </button><button onclick={() => (deleting = '')}>{tr('取消')}</button>
          </div>{/if}
        {#if expandedEntryId === entry.id}
          <div
            class="history-details grid gap-4 border-t border-aura-border bg-aura-surface-soft/50 px-4 py-4 md:grid-cols-2"
            data-testid={`history-details-${entry.id}`}
          >
            <div>
              <p class="aura-section-title">{tr('原文')}</p>
              <p
                class="aura-passage mt-2 whitespace-pre-wrap wrap-anywhere text-xs leading-6 text-aura-text-dim"
                lang={languageTag(entry.source_lang)}
                dir="auto"
              >
                {entry.source_text}
              </p>
            </div>

            <div>
              <p class="aura-section-title">{entry.status === 'success' ? tr('译文') : tr('错误')}</p>
              <p
                class={`mt-2 whitespace-pre-wrap wrap-anywhere text-xs leading-6 ${
                  entry.status === 'success' ? 'aura-passage text-aura-text' : 'text-aura-error/90'
                }`}
                lang={entry.status === 'success' ? languageTag(entry.target_lang) : undefined}
                dir={entry.status === 'success' ? 'auto' : undefined}
              >
                {entry.status === 'success' ? entry.translated_text : systemMessage(entry.error_message ?? '翻译失败。')}
              </p>
            </div>

            {#if entry.usage}
              <div
                class="md:col-span-2 flex flex-wrap gap-x-4 gap-y-1 border-t border-aura-border pt-3 text-xs text-aura-text-muted"
              >
                <span class="font-mono">{tr('输入')} {formatTokenCount(entry.usage.prompt_tokens)}</span>
                <span class="font-mono">{tr('输出')} {formatTokenCount(entry.usage.completion_tokens)}</span>
                <span class="font-mono">{tr('总计')} {formatTokenCount(entry.usage.total_tokens)}</span>
              </div>
            {/if}

            <div class="md:col-span-2">
              <p class="sub">{tr('原方案 ·')} {validAddress(entry) ? destination(entry.api_base_url) : tr('地址无效')} · {entry.model}</p>
              {#if unverifiedStdio(entry)}<p role="alert">{tr('无法核实原程序，请检查后使用当前方案重译。')}</p>{/if}
              {#if current}<p class="sub">
                  {tr('当前方案 ·')} {validAddress(current) ? destination(current.api_base_url) : tr('地址无效')} · {current.model}
                </p>{/if}
              <div class="flex wrap">
                <button
                  class="btn"
                  disabled={replayBlocked(current, entry)}
                  data-testid={'history-retry-' + entry.id}
                  title={tr('使用原始配置重试：') + providerLabel(entry.provider) + ' · ' + entry.model}
                  onclick={() => replay.request(entry.id, true)}
                >
                  {tr('原方案重译')}
                </button>
                <button
                  class="btn"
                  disabled={replayBlocked(current, current)}
                  onclick={() => replay.request(entry.id, false)}
                >
                  {tr('当前方案重译')}
                </button>
              </div>
            </div>
          </div>
        {/if}
      </article>
    {/each}
  </div>
{/if}
