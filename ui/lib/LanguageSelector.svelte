<script lang="ts">
  import { tr } from './i18n.svelte';
  import { LANGUAGES } from './languages';

  type Props = {
    sourceLang: string;
    targetLang: string;
    compact?: boolean;
    disabled?: boolean;
    onswap?: () => void;
    onchange: (source: string, target: string) => void;
  };

  let { sourceLang, targetLang, onchange, compact = false, disabled = false, onswap }: Props = $props();

  function swap() {
    if (sourceLang === 'auto' || disabled) return;
    if (onswap) onswap();
    else onchange(targetLang, sourceLang);
  }
</script>

<div class={compact ? 'pairs' : 'grid gap-2 md:grid-cols-[minmax(0,1fr)_auto_minmax(0,1fr)]'}>
  <label class="space-y-1.5">
    <span class={compact ? 'sr-only' : 'aura-section-title'}>{tr('源语言')}</span>
    <select
      {disabled}
      class={compact ? 'language' : 'aura-console-select'}
      value={sourceLang}
      onchange={(e) => onchange((e.target as HTMLSelectElement).value, targetLang)}
    >
      {#each LANGUAGES as lang}
        <option value={lang.code}>
          {tr(lang.label)}
        </option>
      {/each}
    </select>
  </label>

  <button
    class={compact ? 'swap' : 'aura-console-icon-button self-end'}
    onclick={swap}
    disabled={disabled || sourceLang === 'auto'}
    aria-label={compact ? tr('交换语言与内容') : tr('交换语言')}
    title={compact ? tr('交换语言与内容') : tr('交换语言')}
    type="button"
  >
    <svg
      class="h-4 w-4"
      fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2"
    >
      <path stroke-linecap="round" stroke-linejoin="round" d="M7.5 21L3 16.5m0 0L7.5 12M3 16.5h13.5m0-13.5L21 7.5m0 0L16.5 12M21 7.5H7.5" />
    </svg>
  </button>

  <label class="space-y-1.5">
    <span class={compact ? 'sr-only' : 'aura-section-title'}>{tr('目标语言')}</span>
    <select
      {disabled}
      class={compact ? 'language' : 'aura-console-select'}
      value={targetLang}
      onchange={(e) => onchange(sourceLang, (e.target as HTMLSelectElement).value)}
    >
      {#each LANGUAGES.filter((language) => language.code !== 'auto') as lang}
        <option value={lang.code}>
          {tr(lang.label)}
        </option>
      {/each}
    </select>
  </label>
</div>

<style>
  .pairs {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
    align-items: center;
    padding: 9px 18px;
    gap: 14px;
    color: var(--color-aura-accent);
    border-bottom: 1px solid var(--color-aura-border);
  }
  .language { max-width: 100%; height: 32px; font-weight: 600; cursor: pointer; }
  option { color: var(--color-aura-text); background: var(--color-aura-surface-strong); }
  .swap { padding: 8px; border-radius: 9px; cursor: pointer; }
  .swap:hover { background: var(--color-aura-accent-soft); }
  .swap:disabled { opacity: .45; cursor: default; }
  @media (max-height: 420px) { .pairs { padding-block: 2px; } }
</style>
