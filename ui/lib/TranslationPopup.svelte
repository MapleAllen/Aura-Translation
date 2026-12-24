<script lang="ts">
  import { guestTrialEnabled } from './buildFeatures';
  import { systemMessage, tr } from './i18n.svelte';
  import { onDestroy } from 'svelte';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { invoke } from '@tauri-apps/api/core';
  import type { AppConfig, Provider } from './appConfig';
  import { replayBlocked, unverifiedStdio, type TranslationHistoryEntry, type TranslationUsage } from './translationHistory';
  import type { TranslationProfile } from './translationProfiles';
  import { languageTag, sameLanguage, languageLabel } from './languages';
  import LanguageSelector from './LanguageSelector.svelte';
  import Icon from './TranslationIcon.svelte';
  import { shouldDismissOnEscape } from './windowBehavior';

  type Props = {
    viewState: 'idle' | 'loading' | 'streaming' | 'result' | 'error';
    sourceText: string;
    draftSourceText: string;
    sourceLang: string;
    targetLang: string;
    changedDirection: boolean;
    resultConfig: AppConfig;
    modelLabel: string;
    retryAttempt: number | null;
    translatedText: string;
    previousTranslatedText: string;
    errorMessage: string;
    hasDraftChanges: boolean;
    usage: TranslationUsage | null;
    windowPinned: boolean;
    profiles: TranslationProfile[];
    activeProfileId: string;
    recentEntries: TranslationHistoryEntry[];
    recentConfig?: AppConfig;
    recentLoading: boolean;
    recentError: string;
    guest: boolean;
    maxCharacters: number;
    canSubmit: boolean;
    switchingProfile?: boolean;
    ondraftsourcechange: (value: string) => void;
    onlanguages: (from: string, to: string, swap?: boolean) => void;
    onpastesource?: () => void;
    ontranslatedraft: () => void;
    onresetdraft: () => void;
    onstartnew?: () => void;
    onopensettings?: () => void;
    onTogglePinned: (windowPinned: boolean) => void;
    onretry: () => void;
    oncancel: () => void;
    ondismiss: () => void;
    onescape?: () => void;
    onprofilechange: (profileId: string) => void;
    recent?: boolean;
    oncopyrecent: (entryId: string) => void;
    onretryrecent: (entryId: string) => void;
    oncopy: () => Promise<boolean>;
  };

  let {
    viewState, sourceText, draftSourceText, sourceLang, targetLang, changedDirection, resultConfig,
    modelLabel, retryAttempt, translatedText, previousTranslatedText, errorMessage, hasDraftChanges, usage,
    windowPinned, guest: requestedGuest, maxCharacters, canSubmit, ondraftsourcechange, onlanguages,
    switchingProfile,
    onescape,
    onpastesource, ontranslatedraft, onresetdraft, onstartnew, onopensettings, onTogglePinned,
    onretry, oncancel, ondismiss, oncopy, profiles, activeProfileId, recentEntries, recentConfig, recentLoading,
    recentError, onprofilechange, recent = $bindable(false), oncopyrecent, onretryrecent,
  }: Props = $props();

  const guest = $derived(guestTrialEnabled && requestedGuest);
  const providerLabel: Record<Provider, string> = {
    dsh: 'DeepSeek Harness',
    deepseek: 'DeepSeek', openrouter: 'OpenRouter', ollama: 'Ollama', compatible: tr('兼容接口'), mcp: 'MCP',
  };
  const language = (code: string) => languageLabel(code);
  let details = $state(false);
  let copied = $state('');
  let sourceFeedback = $state('');
  let copyTimer: ReturnType<typeof setTimeout>;
  let sourceTimer: ReturnType<typeof setTimeout>;
  const busy = $derived(viewState === 'loading' || viewState === 'streaming');
  const count = $derived(Array.from(guest ? draftSourceText.trim() : draftSourceText).length);
  const languageConflict = $derived(sameLanguage(sourceLang, targetLang));
  const canTranslate = $derived(canSubmit && !busy && !!draftSourceText.trim() && !languageConflict &&
    (!guest || count <= maxCharacters));
  const result = $derived(previousTranslatedText || translatedText);
  const previous = $derived(!!previousTranslatedText || (!!result && !busy && (hasDraftChanges || changedDirection)));
  const copyLabel = $derived(copied && copied === result ? tr('已复制') : previous ? tr('复制上次译文') : tr('复制译文'));
  const profile = $derived(profiles.find(item => item.id === activeProfileId));
  const profileLabel = $derived([profile?.name, modelLabel].filter(Boolean).join(' · '));

  $effect(() => {
    if (guest || busy) recent = false;
    if (!result || busy) details = false;
    if (copied !== result) copied = '';
  });

  async function copy() {
    const value = result;
    if (!value || !await oncopy() || value !== result) return;
    copied = value;
    clearTimeout(copyTimer);
    copyTimer = setTimeout(() => copied = '', 1800);
  }

  async function copySource() {
    try {
      await invoke('copy_result_to_clipboard', { text: draftSourceText });
      sourceFeedback = tr('已复制');
    } catch {
      sourceFeedback = tr('复制失败');
    }
    clearTimeout(sourceTimer);
    sourceTimer = setTimeout(() => sourceFeedback = '', 1800);
  }

  function shortcuts(event: KeyboardEvent) {
    if (event.isComposing || event.repeat || event.altKey || event.shiftKey || !(event.ctrlKey || event.metaKey)) return;
    if (event.key.toLowerCase() === 'v' && onpastesource && !busy) {
      event.preventDefault();
      onpastesource();
    } else if (event.key === 'Enter' && canTranslate) {
      event.preventDefault();
      ontranslatedraft();
    }
  }

  onDestroy(() => {
    clearTimeout(copyTimer);
    clearTimeout(sourceTimer);
  });
</script>

<svelte:window onkeydown={event => {
  if (event.key !== 'Escape' || event.defaultPrevented || event.repeat) return;
  if (!shouldDismissOnEscape(event.isComposing) || document.querySelector('dialog[open]')) return;
  event.preventDefault();
  if (recent) recent = false;
  else if (details) details = false;
  else onescape?.();
}} />

<main aria-label={guestTrialEnabled && guest ? tr('Aura 在线试译') : tr('Aura 翻译')}>
  <header data-testid="popup-status-bar" data-tauri-drag-region>
    <div class="lights">
      <button aria-label={tr('关闭翻译窗')} title={tr('关闭翻译窗')} onclick={ondismiss}>×</button>
      <button aria-label={tr('最小化')} title={tr('最小化')} onclick={() => getCurrentWindow().minimize()}>−</button>
      <button aria-label={tr('切换最大化')} title={tr('切换最大化')} onclick={() => getCurrentWindow().toggleMaximize()}>+</button>
    </div>
    <h1 data-tauri-drag-region data-testid={guestTrialEnabled && guest ? 'guest-trial-title' : 'window-drag-handle'}>
      {guestTrialEnabled && guest ? tr('试译一段文字') : 'Aura Translation'}
    </h1>
    {#if !guest}
      <button data-testid="recent-toggle-button" aria-label={tr('近期翻译')} title={tr('近期翻译')} aria-expanded={recent}
        onclick={() => recent = !recent}><Icon name="history" /></button>
    {/if}
    <button aria-label={windowPinned ? tr('取消固定') : tr('固定')} aria-pressed={windowPinned}
      title={windowPinned ? tr('取消固定') : tr('固定')} onclick={() => onTogglePinned(!windowPinned)}><Icon name="pin" /></button>
    <button aria-label={tr('打开仪表盘')} title={tr('打开仪表盘')} onclick={onopensettings ?? (() => invoke('open_translation_settings'))}><Icon name="dashboard" /></button>
  </header>

  {#if recent}
    <aside data-testid="recent-translation-list">
      {#if recentLoading}{tr('加载中…')}
      {:else if recentError}{recentError}
      {:else}
        {#each recentEntries as entry (entry.id)}
          <article>
            <div><strong>{entry.source_text}</strong><p>{entry.translated_text || systemMessage(entry.error_message ?? '')}</p></div>
            {#if entry.translated_text}
              <button data-testid={'recent-copy-' + entry.id} aria-label={tr('复制历史译文')}
                onclick={() => oncopyrecent(entry.id)}><Icon name="copy" /></button>
            {/if}
            {#if unverifiedStdio(entry)}<span>{tr('无法核实原程序')}</span>{/if}
            <button disabled={replayBlocked(recentConfig, entry)} data-testid={'recent-retry-' + entry.id} aria-label={tr('按原方案重译')}
              onclick={() => onretryrecent(entry.id)}><Icon name="retry" /></button>
          </article>
        {:else}{tr('暂无记录')}{/each}
      {/if}
    </aside>
  {/if}

  <LanguageSelector compact {sourceLang} {targetLang} disabled={guest || busy} onchange={onlanguages}
    onswap={() => onlanguages(targetLang, sourceLang, true)} />

  <div class="panes" data-testid="popup-main-surface">
    <div class="pane">
      <textarea aria-label={tr('原文')} data-testid="translation-source-input" dir="auto" lang={languageTag(sourceLang)}
        aria-describedby={guestTrialEnabled && guest ? 'guest-trial-notice' : undefined} spellcheck="false" autocomplete="off"
        value={draftSourceText} readonly={busy} placeholder={tr('输入或粘贴原文…')}
        oninput={event => ondraftsourcechange(event.currentTarget.value)} onkeydown={shortcuts}></textarea>
      <div class="actions">
        <small class:warning={guest && count > maxCharacters}>{count}{guest ? ' / ' + maxCharacters : tr(' 字符')}</small>
        {#if onpastesource}<button disabled={busy} onclick={onpastesource}>{tr('粘贴原文')}</button>{/if}
        {#if sourceText && hasDraftChanges && !busy}<button onclick={onresetdraft}>{tr('还原')}</button>{/if}
        {#if !guest}
          <button aria-label={tr('新翻译')} title={tr('新翻译')} disabled={!onstartnew} onclick={onstartnew}><Icon name="clear" /></button>
        {/if}
        <button aria-label={tr('复制原文')} title={tr('复制原文')} disabled={!draftSourceText} onclick={copySource}>
          {#if sourceFeedback}{sourceFeedback}{:else}<Icon name="copy" />{/if}
        </button>
      </div>
    </div>
    <section class="pane result" aria-label={previous ? tr('上次译文') : tr('译文')}>
      <!-- svelte-ignore a11y_no_noninteractive_tabindex (keyboard users scroll long results here) -->
      <div class="output" aria-live="polite" aria-label={tr('译文内容')} role="region" tabindex="0">
        {#if result}
          <p class="translation-output" dir="auto" lang={guest ? 'zh-Hans' : languageTag(resultConfig.target_lang)}
            data-testid={previousTranslatedText ? 'previous-translation-output' : 'translation-output'}>{result}</p>
        {/if}
        {#if details}
          <p class="details" data-testid="popup-context-details">
            {language(resultConfig.source_lang)} → {language(resultConfig.target_lang)} · {providerLabel[resultConfig.provider]} · {resultConfig.model}
            {usage ? ' · ' + usage.total_tokens.toLocaleString() + ' token' : ''}
          </p>
        {/if}
      </div>
      <div class="actions">
        <small>
          {#if previous}{tr('上次译文')} {/if}
          {#if busy}<span data-testid="popup-loading-state">{retryAttempt ? tr('重试 ') + retryAttempt + '…' : tr('翻译中…')}</span>{/if}
        </small>
        {#if result && !guest && !busy}
          <button data-testid="details-toggle-button" aria-label={tr('翻译详情')} aria-expanded={details} onclick={() => details = !details}><Icon name="info" /></button>
        {/if}
        {#if !guest}
          <button aria-label={tr('重新翻译')} title={tr('重新翻译')} disabled={!canTranslate} onclick={ontranslatedraft}><Icon name="retry" /></button>
        {/if}
        {#if result && viewState !== 'streaming'}
          <button aria-label={copyLabel} title={copyLabel} data-testid="copy-translation" onclick={copy}>
            {#if copyLabel === tr('已复制')}{tr('已复制')}{:else}<Icon name="copy" />{/if}
          </button>
        {/if}
      </div>
    </section>
  </div>

  {#if languageConflict}
    <div class="error" role="alert">{tr('源语言和目标语言必须不同。')}</div>
  {:else if viewState === 'error'}
    <div class="error" role="alert" data-testid={guestTrialEnabled && guest ? 'guest-trial-error' : undefined}>
      <span>{systemMessage(errorMessage)}</span>
      {#if !guest && !onopensettings}<button disabled={!canTranslate} onclick={onretry}>{tr('重试')}</button>{/if}
      {#if onopensettings && !guest}<button onclick={onopensettings}>{tr('服务设置')}</button>{/if}
    </div>
  {/if}
  <footer>
    {#if guestTrialEnabled && guest}
      <small id="guest-trial-notice">{tr('提交试译后，这段原文会发送到 Aura 在线试译服务。')}</small>
      <button onclick={onopensettings}>{tr('服务设置')}</button>
    {:else}
      <label class="profile" title={profileLabel}>
        <span>{profileLabel}</span>
        {#if profiles.length > 1}
          <span aria-hidden="true">⌄</span>
          <select aria-label={tr('翻译方案')} data-testid="quick-profile-select" disabled={busy || switchingProfile} value={activeProfileId}
            onchange={event => {
              const selected = event.currentTarget.value;
              event.currentTarget.value = activeProfileId;
              onprofilechange(selected);
            }}>
            {#each profiles as item}<option value={item.id}>{item.name} · {item.model}</option>{/each}
          </select>
        {/if}
      </label>
    {/if}
    {#if busy && !guest}
      <button class="primary" data-translation-cancel onclick={oncancel}><Icon name="stop" />{tr('取消翻译')}</button>
    {:else}
      <button class="primary" data-testid={guestTrialEnabled && guest ? 'guest-trial-submit' : 'translate-submit'}
        disabled={!canTranslate} onclick={ontranslatedraft}><Icon name="submit" />{guestTrialEnabled && guest ? tr('试译') : tr('翻译')}</button>
    {/if}
  </footer>
</main>

<style>
  main {
    --line: var(--color-aura-border);
    --paper: var(--color-aura-surface-strong);
    --accent: var(--color-aura-accent);
    display: flex;
    flex-direction: column;
    height: 100%;
    border: 1px solid var(--line);
    border-radius: 15px;
    overflow: hidden;
    background: var(--paper);
    font-size: 14px;
  }
  header, footer, .actions, article, .lights, .profile, button, .error { display: flex; align-items: center; }
  header, footer { padding: 7px 15px; flex: none; }
  header { background: var(--color-aura-surface-soft); border-bottom: 1px solid var(--line); }
  h1 { flex: 1; font-weight: 600; font-size: 13px; padding-left: 16px; }
  button {
    min-width: 30px;
    min-height: 30px;
    padding: 4px 7px;
    border-radius: 8px;
    gap: 7px;
    justify-content: center;
    cursor: pointer;
    white-space: nowrap;
    color: var(--color-aura-text-dim);
  }
  button:hover, button[aria-pressed=true], button[aria-expanded=true] { background: var(--color-aura-accent-soft); color: var(--accent); }
  button:disabled { opacity: .42; cursor: default; }
  button:focus-visible, .profile:focus-within { outline: 2px solid var(--accent); }
  .lights { gap: 7px; }
  .lights button { min-width: 13px; min-height: 13px; height: 13px; width: 13px; padding: 0; border-radius: 50%; background: #f66b62; color: transparent; }
  .lights button:nth-child(2) { background: #ffc85a; }
  .lights button:nth-child(3) { background: #54c987; }
  .lights:hover button, .lights button:focus-visible { color: #173238; }
  .panes { display: grid; flex: 1; min-height: 0; grid-template-columns: repeat(2, minmax(0, 1fr)); grid-template-rows: minmax(0, 1fr); }
  .pane { display: flex; flex-direction: column; padding: 22px 20px 13px; gap: 12px; }
  .result { background: var(--color-aura-surface-soft); border-left: 1px solid var(--line); }
  textarea, .output {
    font-size: var(--aura-translation-size, 17px);
    line-height: 1.7;
    resize: none;
    outline: none;
    overflow: auto;
    overflow-wrap: anywhere;
    flex: 1;
    min-height: 0;
    user-select: text;
  }
  .translation-output { white-space: pre-wrap; unicode-bidi: plaintext; }
  textarea::placeholder { color: var(--color-aura-text-muted); }
  .actions { font-size: 13px; }
  small, .details { margin-right: auto; font-size: 12px; color: var(--color-aura-text-dim); }
  .details { margin-top: 12px; }
  footer { border-top: 1px solid var(--line); padding: 12px 18px; gap: 10px; }
  .profile { gap: 6px; min-width: 0; position: relative; color: var(--accent); }
  .profile span:first-child { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  select { position: absolute; inset: 0; width: 100%; cursor: pointer; opacity: 0; }
  option { color: var(--color-aura-text); background: var(--paper); }
  .primary { margin-left: auto; padding: 8px 18px; color: white; background: var(--color-aura-action); font-weight: 600; }
  .primary:hover { color: white; background: var(--color-aura-action-hover); }
  aside {
    position: absolute;
    z-index: 5;
    right: 12px;
    top: 44px;
    width: min(400px, 92vw);
    max-height: calc(100vh - 58px);
    overflow: auto;
    background: var(--paper);
    box-shadow: 0 8px 32px var(--color-aura-shadow);
    border: 1px solid var(--line);
    padding: 10px;
    border-radius: 12px;
  }
  article { padding: 8px; }
  article + article { border-top: 1px solid var(--line); }
  article div { flex: 1; min-width: 0; }
  article p, article strong { display: block; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .warning, .error { color: var(--color-aura-error); }
  .error { padding: 4px 16px; background: var(--color-aura-danger-surface); gap: 8px; font-size: 13px; }
  .error span { max-height: 42px; overflow: auto; overflow-wrap: anywhere; margin-right: auto; }
  @media (max-width: 599px) {
    .panes { grid-template-columns: minmax(0, 1fr); grid-template-rows: repeat(2, minmax(0, 1fr)); }
    .result { border-left: 0; border-top: 1px solid var(--line); }
    .pane { padding: 12px 16px 6px; gap: 4px; }
  }
  @media (max-height: 420px) {
    header, footer { padding: 3px 12px; }
    .pane { padding: 3px 12px; gap: 0; }
    .actions button { min-height: 24px; padding: 1px 5px; }
    .primary { padding: 5px 10px; }
  }
</style>
