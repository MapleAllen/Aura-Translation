<script lang="ts">
  import { onDestroy } from 'svelte';
  import type { TranslationUsage } from './translationHistory';

  type Props = {
    viewState: 'idle' | 'loading' | 'streaming' | 'result' | 'error';
    sourceText: string;
    draftSourceText: string;
    sourceLangLabel: string;
    targetLangLabel: string;
    draftDirection?: string;
    sourceLanguageTag?: string;
    targetLanguageTag?: string;
    draftSourceLanguageTag?: string;
    previousTargetLanguageTag?: string;
    draftUsesDifferentLanguages?: boolean;
    providerLabel: string;
    modelLabel: string;
    retryAttempt: number | null;
    translatedText: string;
    previousTranslatedText?: string;
    errorMessage: string;
    showComposer: boolean;
    comparisonOpen?: boolean;
    hasDraftChanges: boolean;
    usage: TranslationUsage | null;
    windowPinned: boolean;
    keepWindowHeight?: boolean;
    guest?: boolean;
    maxCharacters?: number;
    canSubmit?: boolean;
    ondraftsourcechange?: (value: string) => void;
    onpastesource?: () => void;
    ontranslatedraft?: () => void;
    onresetdraft?: () => void;
    onopeneditor?: () => void;
    onstartnew?: () => void;
    ontogglecomparison?: () => void;
    onopensettings?: () => void;
    onTogglePinned?: (windowPinned: boolean) => void;
    onretry?: () => void;
    oncancel?: () => void;
    ondismiss?: () => void;
    oncopy?: () => boolean | void | Promise<boolean | void>;
  };

  let {
    viewState, sourceText, draftSourceText, sourceLangLabel, targetLangLabel, draftDirection, providerLabel,
    sourceLanguageTag = '', targetLanguageTag = '', draftSourceLanguageTag = '', previousTargetLanguageTag = '',
    draftUsesDifferentLanguages = false,
    modelLabel, retryAttempt, translatedText, previousTranslatedText = '', errorMessage, showComposer,
    comparisonOpen = false, hasDraftChanges, usage,
    windowPinned, keepWindowHeight = false, guest = false, maxCharacters = 500, canSubmit = true, ondraftsourcechange,
    onpastesource, ontranslatedraft, onresetdraft, onopeneditor, onstartnew, ontogglecomparison,
    onopensettings, onTogglePinned,
    onretry, oncancel, ondismiss, oncopy,
  }: Props = $props();

  let detailsExpanded = $state(false);
  let copiedResult = $state<{ text: string; previous: boolean; label: string } | null>(null);
  let viewportWidth = $state(0);
  let viewportHeight = $state(0);
  let copyTimer: ReturnType<typeof setTimeout> | undefined;

  const busy = $derived(viewState === 'loading' || viewState === 'streaming');
  const canCancel = $derived(busy && !guest && Boolean(oncancel));
  const editingPersonal = $derived(showComposer && !guest);
  const showDraftSubmit = $derived(editingPersonal && !busy);
  const showEditorError = $derived(editingPersonal && viewState === 'error');
  const errorInHeader = $derived(showEditorError && keepWindowHeight && viewportHeight > 0 && viewportHeight < 180);
  const requestErrorMessage = $derived(errorMessage || '翻译失败，请重试。');
  const count = $derived(guest && showComposer ? Array.from(draftSourceText.trim()).length : 0);
  const canTranslate = $derived(canSubmit && !busy && Boolean(draftSourceText.trim()) && (!guest || count <= maxCharacters));
  const showRecovery = $derived(!guest && viewState === 'error' && !showComposer && canTranslate);
  const showProviderRecovery = $derived(!guest && viewState === 'error' && Boolean(onopensettings));
  const hasResult = $derived(Boolean(translatedText) && (viewState === 'result' || viewState === 'streaming'));
  const showingPrevious = $derived(Boolean(previousTranslatedText));
  const showingEarlierResult = $derived(
    showingPrevious || (showComposer && (hasDraftChanges || draftUsesDifferentLanguages) && viewState === 'result' && hasResult),
  );
  const copyableText = $derived(previousTranslatedText || (viewState === 'result' ? translatedText : ''));
  const hasResultActions = $derived(comparisonOpen || Boolean(copyableText));
  const hasReadableTranslation = $derived(showingPrevious || hasResult);
  const wideComparison = $derived(comparisonOpen && viewportWidth >= 600);
  const outerResultFocus = $derived(hasReadableTranslation && !wideComparison);
  const paneResultFocus = $derived(hasReadableTranslation && wideComparison);
  const stackedResultFocus = $derived(comparisonOpen && outerResultFocus);
  const resultLabel = $derived(showingEarlierResult ? '上次译文' : '译文');
  const outerResultLabel = $derived(comparisonOpen || showComposer ? `原文和${resultLabel}` : resultLabel);
  const hasDetails = $derived(Boolean(providerLabel || modelLabel || usage));
  const direction = $derived(
    sourceLangLabel || targetLangLabel
      ? `${sourceLangLabel || '自动检测'} → ${targetLangLabel || '目标语言'}`
      : '翻译',
  );
  const headerDirection = $derived(editingPersonal && !busy ? draftDirection ?? direction : direction);
  const isGuestIntro = $derived(guest && showComposer && !comparisonOpen && !showingPrevious);
  const copied = $derived(copiedResult?.text === copyableText && copiedResult?.previous === showingPrevious);

  async function copy() {
    const result = { text: copyableText, previous: showingPrevious, label: resultLabel };
    if (!result.text || !oncopy || await oncopy() === false) return;
    if (result.text !== copyableText || result.previous !== showingPrevious) return;
    copiedResult = result;
    clearTimeout(copyTimer);
    copyTimer = setTimeout(() => { copiedResult = null; }, 1800);
  }

  onDestroy(() => clearTimeout(copyTimer));

  $effect(() => {
    sourceText;
    detailsExpanded = false;
  });
</script>

<svelte:window bind:innerWidth={viewportWidth} bind:innerHeight={viewportHeight} />

{#snippet sourceEditor()}
  <div class="composer">
    <div class="input-heading">
      <label for="translation-source">原文</label>
      {#if isGuestIntro}<span class="auxiliary">{direction}</span>{/if}
      {#if onpastesource || (!guest && hasDraftChanges && sourceText && !busy)}
        <div class="source-actions">
          {#if !guest && hasDraftChanges && sourceText && !busy}
            <button class="text-button" type="button" onclick={onresetdraft}>还原</button>
          {/if}
          {#if onpastesource}
            <button class="text-button" type="button" onclick={onpastesource} disabled={busy}>粘贴原文</button>
          {/if}
        </div>
      {/if}
    </div>
    <textarea
      id="translation-source"
      data-testid="translation-source-input"
      aria-describedby={guest ? 'guest-trial-notice' : undefined}
      lang={busy ? sourceLanguageTag : draftSourceLanguageTag}
      dir="auto"
      autocomplete="off"
      spellcheck="false"
      value={draftSourceText}
      readonly={busy}
      oninput={(event) => ondraftsourcechange?.(event.currentTarget.value)}
      onkeydown={(event) => {
        if (event.isComposing || (!event.metaKey && !event.ctrlKey)) return;
        if (event.key.toLowerCase() === 'v' && !event.altKey && onpastesource && !busy) {
          event.preventDefault();
          onpastesource();
        } else if (event.key === 'Enter' && canTranslate) {
          event.preventDefault();
          ontranslatedraft?.();
        }
      }}
      placeholder="在这里输入或修改原文"
    ></textarea>
    {#if guest}
      <div class="trial-note">
        <p id="guest-trial-notice">提交试译后，这段原文会发送到 Aura 在线试译服务。</p>
        <span class:over-limit={count > maxCharacters}>{count} / {maxCharacters}</span>
      </div>
      <div class="compose-actions">
        <span class="shortcut auxiliary">Cmd/Ctrl+Enter</span>
        <button class="action-button" type="button" data-testid="guest-trial-submit"
          onclick={ontranslatedraft} disabled={!canTranslate}>试译</button>
      </div>
    {/if}
  </div>
{/snippet}

{#snippet requestError()}
  <div class="error-state" role="alert" data-testid={guest ? 'guest-trial-error' : undefined}>
    <p>{requestErrorMessage}</p>
    {#if guest && !showComposer}
      <button class="text-button" type="button" data-testid="try-again-button"
        onclick={onretry} disabled={!draftSourceText.trim()}>重试</button>
    {/if}
  </div>
{/snippet}

{#snippet resultText()}
  <p class="aura-passage translation-output" data-testid={showingPrevious ? 'previous-translation-output' : 'translation-output'}
    lang={showingPrevious ? previousTargetLanguageTag : targetLanguageTag}
    dir="auto">{showingPrevious ? previousTranslatedText : translatedText}</p>
{/snippet}

{#snippet resultContent()}
  {#if viewState === 'loading'}
    <div class="state-row" role="status" data-testid="popup-loading-state">
      <span>{retryAttempt === null ? '正在翻译…' : `正在重试（${retryAttempt}/3）…`}</span>
    </div>
  {:else if viewState === 'error' && !showEditorError}
    {@render requestError()}
  {/if}
  {#if showingPrevious || hasResult}
    {#if showingPrevious || (showingEarlierResult && !comparisonOpen)}
      <div class="previous-result">
        {#if !comparisonOpen}<h2 class="previous-result-heading">{resultLabel}</h2>{/if}
        {@render resultText()}
      </div>
    {:else}
      {@render resultText()}
    {/if}
    {#if !showingPrevious && detailsExpanded}
      <p class="source-detail" data-testid="popup-context-details">
        {direction}{providerLabel ? ` · ${providerLabel}` : ''}{modelLabel ? ` · ${modelLabel}` : ''}{usage ? ` · ${usage.total_tokens.toLocaleString()} token` : ''}
      </p>
    {/if}
  {:else if viewState === 'idle' && !showComposer && !comparisonOpen}
    <p class="state-row" data-testid="popup-empty-state">输入或粘贴要翻译的文字。</p>
  {/if}
{/snippet}

<section class="translation-panel" class:comparison-open={comparisonOpen}
  class:constrained-height={keepWindowHeight && (editingPersonal || showRecovery || comparisonOpen)}
  data-translation-frame aria-label={guest ? 'Aura 在线试译' : 'Aura 翻译'}>
  <header class="translation-header" class:has-error={errorInHeader} data-testid="popup-status-bar">
    <div class="translation-heading" data-tauri-drag-region data-testid="window-drag-handle"
      title={errorInHeader ? requestErrorMessage : '拖动窗口'}>
      {#if errorInHeader}
        <p class="heading-error" data-tauri-drag-region role="alert">{requestErrorMessage}</p>
      {:else if isGuestIntro}
        <h1 data-tauri-drag-region data-testid="guest-trial-title">试译一段文字</h1>
      {:else}
        <span class="language-direction" data-tauri-drag-region data-testid="popup-context-row">{headerDirection}</span>
      {/if}
    </div>
    <div class="window-actions">
      {#if !isGuestIntro && onTogglePinned}
        <button class="text-button pin" type="button" aria-pressed={windowPinned}
          onclick={() => onTogglePinned?.(!windowPinned)}>
          {windowPinned ? '已固定' : '固定'}
        </button>
      {/if}
      <button class="icon-button" type="button" title="关闭翻译窗" aria-label="关闭翻译窗" onclick={ondismiss}>
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true">
          <path stroke-linecap="round" d="m6 6 12 12M18 6 6 18"/>
        </svg>
      </button>
    </div>
  </header>

  <!-- svelte-ignore a11y_no_noninteractive_tabindex (A long translation needs a keyboard scroll target.) -->
  <div class="translation-scroll" data-translation-scroll data-testid="popup-main-surface"
    data-translation-result-focus={outerResultFocus && !comparisonOpen ? '' : undefined}
    tabindex={outerResultFocus ? 0 : undefined} role={outerResultFocus ? 'region' : undefined}
    aria-label={outerResultFocus ? outerResultLabel : undefined}>
    <div class="translation-content" data-translation-content>
      {#if comparisonOpen}
        <div class="comparison" id="translation-comparison" data-testid="translation-comparison">
          <section class="comparison-pane" aria-label="原文">
            <div class="pane-scroll" class:has-pane-heading={!showComposer}>
              {#if showComposer}
                {@render sourceEditor()}
              {:else}
                <div class="pane-heading">
                  <h2>原文</h2>
                  {#if onopeneditor}
                    <button class="text-button" type="button" onclick={onopeneditor} disabled={busy}>
                      编辑原文
                    </button>
                  {/if}
                </div>
                <p class="aura-passage comparison-source" data-testid="popup-source-panel"
                  lang={sourceLanguageTag} dir="auto">{sourceText}</p>
              {/if}
            </div>
          </section>
          <section class="comparison-pane" aria-labelledby={paneResultFocus ? undefined : 'comparison-result-heading'}>
            <!-- svelte-ignore a11y_no_noninteractive_tabindex (The wide result pane scrolls independently.) -->
            <div class="pane-scroll has-pane-heading" data-translation-result-focus={paneResultFocus ? '' : undefined}
              tabindex={paneResultFocus ? 0 : undefined} role={paneResultFocus ? 'region' : undefined}
              aria-label={paneResultFocus ? resultLabel : undefined}>
              <div class="pane-heading">
                <h2 id="comparison-result-heading" tabindex={stackedResultFocus ? -1 : undefined}
                  data-translation-result-focus={stackedResultFocus ? 'reveal' : undefined}>{resultLabel}</h2>
              </div>
              {@render resultContent()}
            </div>
          </section>
        </div>
      {:else}
        {#if showComposer}{@render sourceEditor()}{/if}
        {@render resultContent()}
      {/if}
    </div>
  </div>

  {#if showEditorError && !errorInHeader}
    <div class="editor-error">{@render requestError()}</div>
  {/if}

  {#if hasResultActions || canCancel || showDraftSubmit || showRecovery || showProviderRecovery}
    <footer class="translation-footer" class:provider-recovery={showProviderRecovery} data-testid="popup-result-actions">
      <div class="secondary-actions">
        {#if canCancel}
          <button class="text-button" type="button" data-translation-cancel onclick={oncancel}>取消翻译</button>
        {/if}
        {#if showRecovery && !comparisonOpen && onopeneditor}
          <button class="text-button" type="button" onclick={onopeneditor}>编辑原文</button>
        {/if}
        {#if onstartnew}
          <button class="text-button" type="button" aria-keyshortcuts="Control+N Meta+N"
            title="新翻译（Cmd/Ctrl+N）" onclick={onstartnew}>新翻译</button>
        {/if}
        {#if hasResultActions && ontogglecomparison}
          <button class="text-button" type="button" data-testid="source-toggle-button"
            aria-expanded={comparisonOpen} aria-controls={comparisonOpen ? 'translation-comparison' : undefined}
            onclick={ontogglecomparison}>
            {comparisonOpen ? '收起对照' : '展开对照'}
          </button>
        {/if}
        {#if hasResultActions && hasDetails && !showingPrevious}
          <button class="text-button" type="button" data-testid="details-toggle-button"
            aria-expanded={detailsExpanded} onclick={() => (detailsExpanded = !detailsExpanded)}>详情</button>
        {/if}
        {#if onopensettings && (guest || (showProviderRecovery && showComposer))}
          <button class="text-button" type="button" onclick={onopensettings}>服务设置</button>
        {/if}
        {#if showDraftSubmit && !hasResultActions && !showProviderRecovery}
          <span class="auxiliary">Cmd/Ctrl+Enter</span>
        {/if}
      </div>
      {#if copyableText || showDraftSubmit || showRecovery || showProviderRecovery}
        <div class="primary-actions">
          {#if copyableText}
            <button class="copy-action" class:action-button={!showDraftSubmit && !showRecovery} class:text-button={showDraftSubmit || showRecovery}
              type="button" data-testid="copy-translation"
              aria-label={showingEarlierResult ? '复制上次译文' : undefined} onclick={copy}>
              {copied ? '已复制' : `复制${resultLabel}`}
            </button>
          {/if}
          {#if showDraftSubmit}
            <button class="action-button" type="button" aria-keyshortcuts="Control+Enter Meta+Enter"
              title="Cmd/Ctrl+Enter" onclick={ontranslatedraft} disabled={!canTranslate}>
              {sourceText ? '重新翻译全文' : '翻译全文'}
            </button>
          {:else if showProviderRecovery}
            <button class="action-button" type="button" onclick={onopensettings}>服务设置</button>
          {:else if showRecovery}
            <button class="action-button" type="button" data-testid="try-again-button" onclick={onretry}>重试</button>
          {/if}
        </div>
      {/if}
      <span class="sr-only" role="status">{copied && copiedResult ? `${copiedResult.label}已复制到剪贴板` : ''}</span>
    </footer>
  {:else if isGuestIntro && onopensettings}
    <footer class="translation-footer trial-footer">
      <button class="text-button" type="button" onclick={onopensettings}>使用自己的翻译服务</button>
    </footer>
  {/if}
  <span class="sr-only" role="status">{viewState === 'result' && translatedText ? '翻译完成' : ''}</span>
</section>

<style>
  .translation-panel {
    display: flex;
    flex-direction: column;
    width: 100%;
    height: 100%;
    overflow: hidden;
    color: var(--color-aura-text);
    background: var(--color-aura-glass);
    border: 1px solid var(--color-aura-border);
    border-radius: 12px;
    font-family: var(--font-body);
  }
  .translation-header, .translation-footer {
    display: flex;
    flex: none;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 8px 14px;
    background: var(--color-aura-surface-soft);
  }
  .translation-header {
    border-bottom: 1px solid var(--color-aura-border);
  }
  .translation-header.has-error {
    background: var(--color-aura-danger-surface);
  }
  .translation-heading {
    min-width: 0;
    flex: 1;
    display: flex;
    align-items: center;
    min-height: 30px;
    cursor: move;
  }
  h1 {
    font-size: 16px;
    font-weight: 650;
    line-height: 1.35;
  }
  .language-direction {
    font-size: 13px;
    line-height: 1.4;
    font-weight: 650;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .heading-error {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
    overflow-wrap: anywhere;
    font-size: 12px;
    line-height: 1.35;
  }
  .window-actions, .secondary-actions, .primary-actions, .input-heading, .source-actions, .compose-actions {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .translation-scroll {
    min-height: 0;
    flex: 1;
    overflow: auto;
    scrollbar-width: thin;
    scrollbar-color: var(--color-aura-border-accent) transparent;
  }
  [data-translation-result-focus]:focus {
    outline: 2px solid var(--color-aura-accent);
    outline-offset: -2px;
  }
  [data-translation-result-focus='reveal'] {
    scroll-margin-block-start: 12px;
  }
  [data-translation-result-focus='reveal']:focus {
    outline-offset: 3px;
  }
  .translation-content {
    display: grid;
    gap: 12px;
    padding: 14px 16px;
  }
  .comparison-open .translation-content {
    height: 100%;
    padding: 0;
  }
  .comparison {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    min-height: 0;
  }
  .comparison-pane {
    min-height: 0;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .comparison-pane + .comparison-pane {
    border-inline-start: 1px solid var(--color-aura-border);
  }
  .pane-scroll {
    --pane-top-padding: 12px;
    min-height: 0;
    height: 100%;
    overflow: auto;
    padding: var(--pane-top-padding) 16px 16px;
    scrollbar-width: thin;
    scrollbar-color: var(--color-aura-border-accent) transparent;
  }
  .pane-heading {
    display: flex;
    align-items: center;
    justify-content: space-between;
    min-height: 30px;
    margin-bottom: 8px;
  }
  .pane-heading h2 {
    font-size: 13px;
    font-weight: 650;
  }
  .comparison-source {
    font-size: 15px;
    line-height: 1.65;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .comparison-open textarea {
    min-height: 130px;
    max-height: 210px;
  }
  @media (min-width: 600px) {
    .pane-scroll.has-pane-heading {
      padding-block-start: 0;
    }
    .pane-heading {
      position: sticky;
      inset-block-start: 0;
      z-index: 1;
      box-sizing: content-box;
      margin-inline: -16px;
      padding-inline: 16px;
      padding-block-start: var(--pane-top-padding);
      background: var(--color-aura-glass);
    }
  }
  @media (max-width: 599px) {
    .comparison-open .translation-content {
      height: auto;
    }
    .comparison {
      grid-template-columns: minmax(0, 1fr);
    }
    .comparison-pane + .comparison-pane {
      border-inline-start: 0;
      border-top: 1px solid var(--color-aura-border);
    }
    .pane-scroll {
      overflow: visible;
    }
  }
  .translation-output {
    color: var(--color-aura-text);
    font-size: 16px;
    line-height: 1.65;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .translation-output::selection, textarea::selection {
    background: var(--color-aura-accent-soft);
  }
  .previous-result-heading {
    margin-bottom: 5px;
    color: var(--color-aura-text-dim);
    font-size: 13px;
    line-height: 1.4;
    font-weight: 650;
  }
  .pane-scroll .previous-result {
    margin-top: 12px;
  }
  .source-detail {
    padding-top: 9px;
    border-top: 1px solid var(--color-aura-border);
    color: var(--color-aura-text-dim);
    font-size: 13px;
    line-height: 1.5;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
  }
  .translation-footer {
    border-top: 1px solid var(--color-aura-border);
  }
  .trial-footer {
    background: var(--color-aura-glass);
    justify-content: flex-start;
  }
  button {
    cursor: pointer;
  }
  .text-button, .icon-button, .action-button {
    min-height: 30px;
    padding: 4px 8px;
    border-radius: 6px;
    font-size: 13px;
    font-weight: 550;
    line-height: 1.4;
    white-space: nowrap;
  }
  .text-button, .icon-button {
    color: var(--color-aura-text-dim);
  }
  .text-button:hover:enabled, .icon-button:hover, .pin[aria-pressed=true] {
    color: var(--color-aura-text);
    background: var(--color-aura-accent-soft);
  }
  .icon-button {
    display: grid;
    place-items: center;
    padding: 0;
    width: 30px;
  }
  .icon-button svg {
    width: 16px;
    height: 16px;
  }
  .action-button {
    background: var(--color-aura-action, #1c58af);
    color: #fff;
    padding-inline: 11px;
  }
  .action-button:hover {
    background: var(--color-aura-action-hover, #16488f);
  }
  .action-button:disabled, .text-button:disabled {
    background: var(--color-aura-surface-soft);
    color: var(--color-aura-text-muted);
    cursor: default;
  }
  .copy-action {
    min-width: 76px;
  }
  button:focus-visible, textarea:focus-visible {
    outline: 2px solid var(--color-aura-accent);
    outline-offset: 2px;
  }
  .composer {
    display: grid;
    gap: 8px;
    min-width: 0;
  }
  .input-heading {
    justify-content: space-between;
  }
  label {
    font-size: 13px;
    font-weight: 650;
  }
  textarea {
    width: 100%;
    min-height: 100px;
    max-height: 160px;
    resize: vertical;
    padding: 10px;
    border: 1px solid var(--color-aura-border);
    border-radius: 8px;
    background: var(--color-aura-surface-strong);
    color: var(--color-aura-text);
    caret-color: var(--color-aura-accent);
    font-size: 15px;
    line-height: 1.55;
    user-select: text;
  }
  textarea::placeholder, .auxiliary, .trial-note, .state-row {
    color: var(--color-aura-text-dim);
  }
  .auxiliary, .trial-note {
    font-size: 12px;
  }
  .trial-note {
    display: flex;
    gap: 8px;
    justify-content: space-between;
    line-height: 1.45;
  }
  .trial-note span {
    flex: none;
    font-variant-numeric: tabular-nums;
  }
  .trial-note .over-limit {
    color: var(--color-aura-error);
    font-weight: 650;
  }
  .compose-actions {
    justify-content: flex-end;
  }
  .shortcut {
    margin-right: auto;
  }
  .state-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    min-height: 30px;
    font-size: 13px;
  }
  .error-state {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 8px 10px;
    border-radius: 8px;
    color: var(--color-aura-text);
    background: var(--color-aura-danger-surface);
    font-size: 13px;
    line-height: 1.5;
    overflow-wrap: anywhere;
  }
  .editor-error {
    flex: none;
    max-height: min(5rem, 28vh);
    margin: 0 14px 6px;
    overflow: auto;
  }
  @media (max-width: 380px) {
    .translation-footer.provider-recovery {
      padding-inline: 8px;
    }
    .provider-recovery .text-button {
      padding-inline: 6px;
    }
  }
  @media (max-height: 220px) {
    .constrained-height .translation-header,
    .constrained-height .translation-footer,
    .constrained-height .error-state {
      padding-block: 4px;
    }
    .constrained-height:not(.comparison-open) .translation-content {
      padding-block: 6px;
    }
    .constrained-height .pane-scroll {
      --pane-top-padding: 6px;
      padding-block-end: 6px;
    }
    .constrained-height .composer {
      gap: 4px;
    }
    .constrained-height textarea {
      height: 3.5rem;
      min-height: 3.5rem;
      padding: 6px 8px;
    }
  }
  @media (prefers-color-scheme:dark) {
    .translation-panel {
      --color-aura-action: #275eae;
      --color-aura-action-hover: #2366c3;
    }
  }
</style>
